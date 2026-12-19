// Terrane GPU kernel of `erosion.thermal_erosion`, tile phase (owner GP4b). Joined after the
// shared COMMON.
//
// The two-layer integer kernel of pack erosion (`talus.rs`) on 32-bit words: heights are whole
// numbers of quanta (65536 per metre), stored relative to an offset the host picks per window,
// split into `bed` (bedrock surface) and `deb` (debris depth). One step is two Jacobi passes
// over the old state, like the CPU:
//
//   `weather`: where the bedrock stands above a neighbour's surface by more than the cliff
//              slope, part of the excess bedrock becomes debris (`deb1 = deb + conv`).
//   `flux`:    debris flux over the 8 neighbours. The flux of an edge is a pure function of the
//              two cells (`edge_flux`), computed by the sender and by the receiver from the same
//              integers with multiplications only (no add that a driver could fuse), so both get
//              the same whole number and no quantum is lost. Then the removal mask.
//
// `finish` turns the last state into metres: the change of the surface since the start and the
// debris depth (f32 bits written into the two free state buffers).
//
// Tables (`tab`, f32): [0..8) talus drop per direction in quanta, [8..16) cliff drop in quanta,
// [16..24) flux weight per direction (rate x anisotropy x 0.5), [24] weathering factor
// (weathering x 0.5, or 0.5 in Collapse mode), [25] removal rate, [26] metres per quantum.

struct ThermalUniforms {
    // Window size in pixels.
    w: u32,
    h: u32,
    // Bits: 1 erode bedrock, 2 area mask bound, 4 removal mask bound.
    flags: u32,
    pad0: u32,
};

@group(0) @binding(1) var<uniform> u: ThermalUniforms;
@group(0) @binding(2) var<storage, read> tab: array<f32>;
@group(0) @binding(3) var<storage, read> area: array<f32>;
@group(0) @binding(4) var<storage, read> removal: array<f32>;
@group(0) @binding(5) var<storage, read> cur_bed: array<i32>;
@group(0) @binding(6) var<storage, read> cur_deb: array<i32>;
// `weather` writes it, `flux` reads it; `finish` binds the start surface here.
@group(0) @binding(7) var<storage, read_write> deb1: array<i32>;
// `flux` writes the next state; `finish` writes f32 bits of the results.
@group(0) @binding(8) var<storage, read_write> next_bed: array<i32>;
@group(0) @binding(9) var<storage, read_write> next_deb: array<i32>;

const FLAG_ERODE: u32 = 1u;
const FLAG_AREA: u32 = 2u;
const FLAG_REMOVAL: u32 = 4u;

// D8 offsets (E, N, W, S, NE, NW, SW, SE), the order of the CPU kernel.
fn d8(k: u32) -> vec2<i32> {
    var t = array<vec2<i32>, 8>(
        vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(-1, 0), vec2<i32>(0, -1),
        vec2<i32>(1, 1), vec2<i32>(-1, 1), vec2<i32>(-1, -1), vec2<i32>(1, -1),
    );
    return t[k];
}

// Opposite direction of k.
fn opp(k: u32) -> u32 {
    if (k < 4u) { return (k + 2u) % 4u; }
    return 4u + (k - 2u) % 4u;
}

// Index of neighbour k of pixel p, or -1 outside the window.
fn nb(p: vec2<u32>, k: u32) -> i32 {
    let d = d8(k);
    let nx = i32(p.x) + d.x;
    let ny = i32(p.y) + d.y;
    if (nx < 0 || ny < 0 || nx >= i32(u.w) || ny >= i32(u.h)) { return -1; }
    return ny * i32(u.w) + nx;
}

fn area_of(i: u32) -> f32 {
    if ((u.flags & FLAG_AREA) == 0u) { return 1.0; }
    return area[i];
}

fn surface(i: u32) -> i32 {
    return cur_bed[i] + cur_deb[i];
}

// Edge flux in quanta from a cell with surface hi, debris di (after weathering) and area ai to
// a neighbour with surface hj in direction k.
fn edge_flux(k: u32, hi: i32, hj: i32, di: i32, ai: f32) -> i32 {
    if (di <= 0 || ai <= 0.0) { return 0; }
    let e = f32(hi - hj) - tab[k];
    if (e <= 0.0) { return 0; }
    let f = i32(tab[16u + k] * ai * e);
    return min(f, di / 8);
}

// Pass 1: weathering. deb1 = deb + the bedrock that turns into debris.
@compute @workgroup_size(8, 8, 1)
fn weather(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let i = p.y * u.w + p.x;
    var conv: i32 = 0;
    if ((u.flags & FLAG_ERODE) != 0u) {
        let ai = area_of(i);
        // the exposed bedrock above the neighbour's surface (node impl_version 2)
        let hc = cur_bed[i];
        var ex: f32 = 0.0;
        if (ai > 0.0) {
            for (var k: u32 = 0u; k < 8u; k = k + 1u) {
                let j = nb(p, k);
                if (j >= 0) {
                    let e = f32(hc - surface(u32(j))) - tab[8u + k];
                    if (e > ex) { ex = e; }
                }
            }
        }
        if (ex > 0.0) {
            conv = i32(tab[24] * ai * ex);
        }
    }
    deb1[i] = cur_deb[i] + conv;
}

// Pass 2: debris flux over the 8 neighbours, then the removal mask.
@compute @workgroup_size(8, 8, 1)
fn flux(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let i = p.y * u.w + p.x;
    let hi = surface(i);
    let di = deb1[i];
    let ai = area_of(i);
    var out: i32 = 0;
    var inn: i32 = 0;
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        let jj = nb(p, k);
        if (jj >= 0) {
            let j = u32(jj);
            let hj = surface(j);
            out = out + edge_flux(k, hi, hj, di, ai);
            inn = inn + edge_flux(opp(k), hj, hi, deb1[j], area_of(j));
        }
    }
    var d = di - out + inn;
    let rm = tab[25];
    if ((u.flags & FLAG_REMOVAL) != 0u && rm > 0.0) {
        let f = rm * clamp(removal[i], 0.0, 1.0);
        if (f > 0.0 && d > 0) {
            let q = min(i32(f32(d) * f), d);
            d = d - q;
        }
    }
    // the surface was bed + deb; weathering moved `deb1 - deb` from the bedrock to the debris
    next_bed[i] = cur_bed[i] - (di - cur_deb[i]);
    next_deb[i] = d;
}

// The results in metres: change of the surface since the start (the start surface is bound
// at binding 7) and the debris depth.
@compute @workgroup_size(8, 8, 1)
fn finish(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let i = p.y * u.w + p.x;
    let m = tab[26];
    next_bed[i] = bitcast<i32>(f32(surface(i) - deb1[i]) * m);
    next_deb[i] = bitcast<i32>(f32(cur_deb[i]) * m);
}
