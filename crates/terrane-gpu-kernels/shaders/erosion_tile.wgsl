// Terrane GPU kernel of the tile phase of `erosion.hydraulic_erosion` and `erosion.cut_deepen`
// (owner GP7). Joined after the shared COMMON.
//
// The two Jacobi loops the pack offers through `terrane_core::node::offload` (one dispatch is
// one step; the host swaps `cur` and `next` between steps):
//
//   `incise`: guided incision with a frozen discharge (pack erosion `incise.rs`). Every cell
//             cuts toward the lower neighbour with the best `slope * (1 + dot(dir, unit) / 2)`;
//             the cut is `kdt * sqrt(A) * slope`, at most half the drop.
//   `relax`:  the one-layer float relaxation (pack erosion `talus::relax`, and `relax_floored`
//             with a floor): cell i sends `wr[k] * a_i * (h_i - h_j - t[k])` to every lower
//             neighbour j beyond the talus drop. With a floor, a cell at its floor sends
//             nothing (its weight is 0) and the result is clamped to the floor.
//
// The CPU computes the relaxation sums in f64; here they are f32 (within the tolerance of the
// kernel spec). The incision is f32 on both sides.
//
// Constants (`k`, f32), as the pack writes them (`incise_consts`, `relax_consts`):
//   incise: [0..8) edge length in metres per direction, [8..24) unit vector (x, y) per direction;
//   relax:  [0] 1 with a floor, [1..9) talus drop t[k] in metres, [9..17) weight wr[k].

struct TileUniforms {
    // Grid size in cells.
    w: u32,
    h: u32,
    pad0: u32,
    pad1: u32,
};

@group(0) @binding(1) var<uniform> u: TileUniforms;
@group(0) @binding(2) var<storage, read> k: array<f32>;
// incise: sqrt of the drainage area; relax: area weights.
@group(0) @binding(3) var<storage, read> in0: array<f32>;
// incise: erodibility per cell; relax: the floor (a dummy word without one).
@group(0) @binding(4) var<storage, read> in1: array<f32>;
// incise: flow direction, two values per cell; relax: a dummy word.
@group(0) @binding(5) var<storage, read> in2: array<f32>;
@group(0) @binding(6) var<storage, read> cur: array<f32>;
@group(0) @binding(7) var<storage, read_write> next: array<f32>;

// D8 offsets (E, N, W, S, NE, NW, SW, SE), the order of the CPU kernels.
fn d8(i: u32) -> vec2<i32> {
    var t = array<vec2<i32>, 8>(
        vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(-1, 0), vec2<i32>(0, -1),
        vec2<i32>(1, 1), vec2<i32>(-1, 1), vec2<i32>(-1, -1), vec2<i32>(1, -1),
    );
    return t[i];
}

// Opposite direction of d.
fn opp(d: u32) -> u32 {
    if (d < 4u) { return (d + 2u) % 4u; }
    return 4u + (d - 2u) % 4u;
}

// Index of neighbour d of pixel p, or -1 outside the grid.
fn nb(p: vec2<u32>, d: u32) -> i32 {
    let o = d8(d);
    let nx = i32(p.x) + o.x;
    let ny = i32(p.y) + o.y;
    if (nx < 0 || ny < 0 || nx >= i32(u.w) || ny >= i32(u.h)) { return -1; }
    return ny * i32(u.w) + nx;
}

@compute @workgroup_size(8, 8, 1)
fn incise(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let i = p.y * u.w + p.x;
    let hi = cur[i];
    let dir = vec2<f32>(in2[2u * i], in2[2u * i + 1u]);
    var best = 0.0;
    var drop = 0.0;
    var slope = 0.0;
    for (var d = 0u; d < 8u; d = d + 1u) {
        let j = nb(p, d);
        if (j < 0) { continue; }
        let dz = hi - cur[u32(j)];
        if (dz <= 0.0) { continue; }
        let s = dz / k[d];
        let dot_u = dir.x * k[8u + 2u * d] + dir.y * k[9u + 2u * d];
        let score = s * (1.0 + 0.5 * dot_u);
        if (score > best) {
            best = score;
            drop = dz;
            slope = s;
        }
    }
    var cut = 0.0;
    if (drop > 0.0) {
        cut = min(max(in1[i], 0.0) * max(in0[i], 0.0) * slope, 0.5 * drop);
    }
    next[i] = hi - cut;
}

// Relaxation weight of cell i: its area weight, or 0 at its floor (with a floor).
fn weight(i: u32) -> f32 {
    if (k[0] > 0.5 && !(cur[i] > in1[i])) { return 0.0; }
    return in0[i];
}

@compute @workgroup_size(8, 8, 1)
fn relax(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let i = p.y * u.w + p.x;
    let hi = cur[i];
    let ai = weight(i);
    var out = 0.0;
    var inn = 0.0;
    for (var d = 0u; d < 8u; d = d + 1u) {
        let jj = nb(p, d);
        if (jj < 0) { continue; }
        let j = u32(jj);
        let hj = cur[j];
        let e = hi - hj - k[1u + d];
        if (e > 0.0 && ai > 0.0) {
            out = out + k[9u + d] * ai * e;
        }
        let o = opp(d);
        let e2 = hj - hi - k[1u + o];
        if (e2 > 0.0) {
            let aj = weight(j);
            if (aj > 0.0) {
                inn = inn + k[9u + o] * aj * e2;
            }
        }
    }
    var v = hi - out + inn;
    if (k[0] > 0.5) { v = max(v, in1[i]); }
    next[i] = v;
}
