// Terrane GPU kernel of the tile phase of `aeolian.snow_cover` (owner GP7). Joined after the
// shared COMMON. The kernel of `aeolian.wind_sand` joins `sand.wgsl` after this file and uses
// its bindings, its B-spline copy and its relaxation.
//
// Passes (one dispatch each; the host swaps `cur` and `next` between relaxation steps):
//
//   `upsample`: the layer depth at S copied onto the window with a cubic B-spline (pack aeolian
//               `common::onto_smooth`), negative and non-finite values set to 0. The host
//               gives the taps of every column and row (index into the source block and the
//               four weights, computed in f64 like the CPU) and the source block with its edges
//               already extended. The CPU sums in f64, the GPU in f32.
//   `surface`:  the height or the snow mask on the core region (below).
//   `relax`:    one step of the layered relaxation (pack aeolian `relax.rs`): a movable layer
//               on a fixed bed, Jacobi over the 8 neighbours. The flux of an edge is the CPU's
//               `flux`, an antisymmetric function of the two cells, so the layer volume is kept
//               up to float rounding. Rule Talus (slope limit) or Diffuse (depth difference,
//               not across steep bed).
//
// Constants (`k`, f32): [0..8) edge length in metres per direction (the CPU's `N8` lengths
// times the pixel size, f32), [8] rate, [9] tan, [10] rule (0 Talus, 1 Diffuse).
// Taps (`tx`, `ty`): five values per column or row: the first tap's index in the source block
// (a whole number), then the four weights.

struct AeolianUniforms {
    // Window size in pixels.
    w: u32,
    h: u32,
    // upsample: size of the source block; sand `finish`: size of the core region.
    sw: u32,
    sh: u32,
    // sand `finish`: offset of the core region in the window.
    ox: u32,
    oy: u32,
    pad0: u32,
    pad1: u32,
};

@group(0) @binding(1) var<uniform> u: AeolianUniforms;
@group(0) @binding(2) var<storage, read> k: array<f32>;
@group(0) @binding(3) var<storage, read> bed: array<f32>;
@group(0) @binding(4) var<storage, read> cur: array<f32>;
@group(0) @binding(5) var<storage, read_write> next: array<f32>;
@group(0) @binding(6) var<storage, read> tx: array<f32>;
@group(0) @binding(7) var<storage, read> ty: array<f32>;

// Share of a cell's layer one edge can take at most (the CPU's `CAP`).
const CAP: f32 = 0.125;

// Neighbour offsets in the CPU's `N8` order.
fn n8(d: u32) -> vec2<i32> {
    var t = array<vec2<i32>, 8>(
        vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(-1, 0), vec2<i32>(0, -1),
        vec2<i32>(1, 1), vec2<i32>(-1, 1), vec2<i32>(-1, -1), vec2<i32>(1, -1),
    );
    return t[d];
}

@compute @workgroup_size(8, 8, 1)
fn upsample(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let cx = 5u * p.x;
    let cy = 5u * p.y;
    let i0 = u32(tx[cx]);
    let j0 = u32(ty[cy]);
    var v = 0.0;
    for (var b = 0u; b < 4u; b = b + 1u) {
        let row = (j0 + b) * u.sw + i0;
        for (var a = 0u; a < 4u; a = a + 1u) {
            v = v + ty[cy + 1u + b] * tx[cx + 1u + a] * cur[row + a];
        }
    }
    // the CPU keeps finite values at least 0 and sets the others to 0 (NaN fails both tests)
    var o = 0.0;
    if (v > 0.0 && v <= 3.40282347e38) { o = v; }
    next[p.y * u.w + p.x] = o;
}

// Flux from cell i (bed bi, layer li) to cell j over an edge of d metres (the CPU's `flux`).
fn flux(bi: f32, li: f32, bj: f32, lj: f32, d: f32) -> f32 {
    let rate = k[8];
    let tan = k[9];
    if (k[10] < 0.5) {
        let dh = (bi + li) - (bj + lj);
        let lim = tan * d;
        if (dh > 0.0) {
            let e = dh - lim;
            if (e > 0.0) { return min(rate * e, li * CAP); }
            return 0.0;
        }
        let e = -dh - lim;
        if (e > 0.0) { return -min(rate * e, lj * CAP); }
        return 0.0;
    }
    if (abs(bi - bj) > tan * d) { return 0.0; }
    let dl = li - lj;
    if (dl > 0.0) { return min(rate * dl, li * CAP); }
    return -min(rate * -dl, lj * CAP);
}

@compute @workgroup_size(8, 8, 1)
fn relax(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let i = p.y * u.w + p.x;
    let bi = bed[i];
    let li = cur[i];
    var v = li;
    for (var d = 0u; d < 8u; d = d + 1u) {
        let o = n8(d);
        let nx = i32(p.x) + o.x;
        let ny = i32(p.y) + o.y;
        if (nx < 0 || ny < 0 || nx >= i32(u.w) || ny >= i32(u.h)) { continue; }
        let j = u32(ny) * u.w + u32(nx);
        v = v - flux(bi, li, bed[j], cur[j], k[d]);
    }
    next[i] = max(v, 0.0);
}

// `surface`: one output of Snow Cover on the core region (`sw x sh` at `ox, oy` in the window;
// the grid of the dispatch is the core): k[0] = 0 gives the height (bed + snow), k[0] = 1 the
// snow mask (snow / k[1], clamped to 0..1; the CPU's `saturate(d / mask_depth)`).
@compute @workgroup_size(8, 8, 1)
fn surface(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let wi = (p.y + u.oy) * u.w + p.x + u.ox;
    let d = cur[wi];
    var v = bed[wi] + d;
    if (k[0] > 0.5) {
        v = clamp(d / k[1], 0.0, 1.0);
    }
    next[p.y * u.sw + p.x] = v;
}
