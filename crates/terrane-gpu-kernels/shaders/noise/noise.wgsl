// GPU kernel of `basic.noise` (owner GP3). Joined after the shared WGSL (COMMON, CELL, HASH).
//
// It follows the fixed-point steps of E3 (`terrane_core::noise::value`, steps 1-8, and the
// simplex skew of `noise::simplex`, steps 1-6) one by one, in u32 words: no f64, no f32 world
// coordinate, gradients from the hash through the DIR2 table (no sin or cos). The float part
// repeats the CPU's operations in the CPU's order. Host-made data:
//
// - uniform `hd`: 28 words (see `noise.rs`, `header`); word 24 is the bias of the octave fade
//   (HR7): the mean of the faded part of the terms, added to the sum before it is normalised;
// - storage `tab`: words 0..32 are DIR2 (16 directions as f32 bits, x then y), then one record
//   of 16 words per octave: the main sum's octaves, then the 4 octaves of the warp x noise, then
//   the 4 of the warp y noise. Record: freq lo, freq hi, offset cell x lo, hi, offset cell y lo,
//   hi, offset fraction x, y, seed lo, hi, salt, round, amplitude bits, 3 unused.
// - storage `out_height`: one f32 per pixel.

struct NoiseHeader {
    v: array<vec4<u32>, 7>,
};

@group(0) @binding(1) var<uniform> hd: NoiseHeader;
@group(0) @binding(2) var<storage, read> tab: array<u32>;
@group(0) @binding(3) var<storage, read_write> out_height: array<f32>;

const H_IX0: u32 = 0u;
const H_IY0: u32 = 2u;
const H_PXQ: u32 = 4u;
const H_KIND: u32 = 6u;
const H_BASIS: u32 = 7u;
const H_OCTAVES: u32 = 8u;
const H_NORM: u32 = 9u;
const H_AMPLITUDE: u32 = 10u;
const H_BASE: u32 = 11u;
const H_JITTER: u32 = 12u;
const H_CELL_VALUE: u32 = 13u;
const H_WARP: u32 = 14u;
const H_WARP_AMP: u32 = 15u;
const H_WARP_OCTAVES: u32 = 16u;
const H_WARP_NORM_X: u32 = 17u;
const H_WARP_NORM_Y: u32 = 18u;
const H_G2: u32 = 19u;
const H_SIMPLEX_SCALE: u32 = 20u;
const H_GRADIENT_SCALE: u32 = 21u;
const H_CELL_F2_SCALE: u32 = 22u;
const H_SALT_Y: u32 = 23u;
const H_BIAS: u32 = 24u;

const TAB_OCTAVES: u32 = 32u;
const REC: u32 = 16u;

// Q0.32 constants of the simplex skew (noise::simplex::F2_Q, G2_Q).
const F2_Q: u32 = 1572067139u;
const G2_Q: u32 = 907633386u;

const INV_2_24: f32 = 1.0 / 16777216.0;
const INV_2_23: f32 = 1.0 / 8388608.0;

fn hw(i: u32) -> u32 {
    return hd.v[i / 4u][i % 4u];
}

fn hf(i: u32) -> f32 {
    return bitcast<f32>(hw(i));
}

fn hcell(i: u32) -> vec2<u32> {
    return vec2<u32>(hw(i), hw(i + 1u));
}

fn dir2(h: u32) -> vec2<f32> {
    let k = (h >> 28u) * 2u;
    return vec2<f32>(bitcast<f32>(tab[k]), bitcast<f32>(tab[k + 1u]));
}

// ---- 64-bit words ---------------------------------------------------------------------------

fn is_neg(a: vec2<u32>) -> bool {
    return bitcast<i32>(a.y) < 0;
}

fn sign_word(w: u32) -> u32 {
    return select(0u, 0xffffffffu, bitcast<i32>(w) < 0);
}

// Low 64 bits of a * b (wrapping; the same for signed and unsigned words).
fn mul64_lo(a: vec2<u32>, b: vec2<u32>) -> vec2<u32> {
    let w = cell_mul_wide(a.x, b.x);
    return vec2<u32>(w.x, w.y + a.x * b.y + a.y * b.x);
}

// The full unsigned 128-bit product of two u64, words low first.
fn mul64_full(a: vec2<u32>, b: vec2<u32>) -> vec4<u32> {
    let p00 = cell_mul_wide(a.x, b.x);
    let p01 = cell_mul_wide(a.x, b.y);
    let p10 = cell_mul_wide(a.y, b.x);
    let p11 = cell_mul_wide(a.y, b.y);
    var r1 = p00.y;
    var c1 = 0u;
    r1 = r1 + p01.x;
    c1 = c1 + select(0u, 1u, r1 < p01.x);
    r1 = r1 + p10.x;
    c1 = c1 + select(0u, 1u, r1 < p10.x);
    var r2 = p11.x;
    var c2 = 0u;
    r2 = r2 + p01.y;
    c2 = c2 + select(0u, 1u, r2 < p01.y);
    r2 = r2 + p10.y;
    c2 = c2 + select(0u, 1u, r2 < p10.y);
    r2 = r2 + c1;
    c2 = c2 + select(0u, 1u, r2 < c1);
    return vec4<u32>(p00.x, r1, r2, p11.y + c2);
}

// ---- 128-bit two's complement words (low first) ---------------------------------------------

fn w_add(a: vec4<u32>, b: vec4<u32>) -> vec4<u32> {
    let r0 = a.x + b.x;
    let c0 = select(0u, 1u, r0 < a.x);
    let s1 = a.y + b.y;
    let r1 = s1 + c0;
    let c1 = select(0u, 1u, s1 < a.y) + select(0u, 1u, r1 < s1);
    let s2 = a.z + b.z;
    let r2 = s2 + c1;
    let c2 = select(0u, 1u, s2 < a.z) + select(0u, 1u, r2 < s2);
    return vec4<u32>(r0, r1, r2, a.w + b.w + c2);
}

fn w_neg(a: vec4<u32>) -> vec4<u32> {
    return w_add(~a, vec4<u32>(1u, 0u, 0u, 0u));
}

fn w_sub(a: vec4<u32>, b: vec4<u32>) -> vec4<u32> {
    return w_add(a, w_neg(b));
}

// a * m (wrapping), m unsigned.
fn w_mul_u32(a: vec4<u32>, m: u32) -> vec4<u32> {
    let p0 = cell_mul_wide(a.x, m);
    let p1 = cell_mul_wide(a.y, m);
    let p2 = cell_mul_wide(a.z, m);
    let r1 = p0.y + p1.x;
    let c1 = select(0u, 1u, r1 < p0.y);
    let s2 = p1.y + p2.x;
    let r2 = s2 + c1;
    let c2 = select(0u, 1u, s2 < p1.y) + select(0u, 1u, r2 < s2);
    return vec4<u32>(p0.x, r1, r2, p2.y + a.w * m + c2);
}

// Arithmetic shift right by 32 (floor).
fn w_sar32(a: vec4<u32>) -> vec4<u32> {
    return vec4<u32>(a.y, a.z, a.w, sign_word(a.w));
}

// A signed i64 (two words) widened.
fn w_from_cell(c: vec2<u32>) -> vec4<u32> {
    let s = sign_word(c.y);
    return vec4<u32>(c.x, c.y, s, s);
}

// (cell << 32) + frac.
fn w_from_cell_frac(c: vec2<u32>, f: u32) -> vec4<u32> {
    return vec4<u32>(f, c.x, c.y, sign_word(c.y));
}

// a > b, signed.
fn w_gt(a: vec4<u32>, b: vec4<u32>) -> bool {
    if (a.w != b.w) {
        return bitcast<i32>(a.w) > bitcast<i32>(b.w);
    }
    if (a.z != b.z) {
        return a.z > b.z;
    }
    if (a.y != b.y) {
        return a.y > b.y;
    }
    return a.x > b.x;
}

// Simplex step 5: `((q >> 9) clamped to i32) as f32 * 2^-23`.
fn small_to_f32(q: vec4<u32>) -> f32 {
    let s0 = (q.x >> 9u) | (q.y << 23u);
    let s1 = (q.y >> 9u) | (q.z << 23u);
    let s2 = (q.z >> 9u) | (q.w << 23u);
    let s3 = bitcast<u32>(bitcast<i32>(q.w) >> 9u);
    let ext = sign_word(s0);
    var v: i32;
    if (s1 == ext && s2 == ext && s3 == ext) {
        v = bitcast<i32>(s0);
    } else if (bitcast<i32>(s3) < 0) {
        v = -2147483647 - 1;
    } else {
        v = 2147483647;
    }
    return f32(v) * INV_2_23;
}

// ---- coordinates (E3 steps 2, 5, 6, 7, 8) ---------------------------------------------------

// Step 2: centre of world pixel index i, ((2 i + 1) * px_q) >> 1. The product fits an i64 on
// every grid that `Grid::new` accepts, so its low 64 bits are the product.
fn pixel_center(i: vec2<u32>, px_q: vec2<u32>) -> vec2<u32> {
    let t = cell_add(cell_shl(i, 1u), vec2<u32>(1u, 0u));
    return cell_shr(mul64_lo(t, px_q), 1u);
}

// Step 5: (fraction word, cell lo, cell hi) of x_q * f_q (signed * unsigned, i128).
fn lattice_axis(xq: vec2<u32>, f: vec2<u32>) -> vec3<u32> {
    let u = mul64_full(xq, f);
    var hi = vec2<u32>(u.z, u.w);
    if (is_neg(xq)) {
        hi = cell_sub(hi, f);
    }
    return vec3<u32>(u.y, hi.x, hi.y);
}

// Step 7.
fn frac_t(f: u32) -> f32 {
    return f32(f >> 8u) * INV_2_24;
}

// Step 8: a displacement in metres as Q32.32.
fn q32_from_f32_signed(d0: f32) -> vec2<u32> {
    let d = clamp(d0, -2147483648.0, 2147483520.0);
    let fl = floor(d);
    let int_part = i32(fl);
    let frac = d - fl;
    let frac24 = min(u32(frac * 16777216.0), 0xffffffu);
    return vec2<u32>(frac24 << 8u, bitcast<u32>(int_part));
}

// A lattice position: cells and fraction words.
struct LPos {
    cx: vec2<u32>,
    cy: vec2<u32>,
    fx: u32,
    fy: u32,
};

// Steps 5 and 6 for octave record `r`.
fn octave_lattice(r: u32, wx: vec2<u32>, wy: vec2<u32>) -> LPos {
    let f = vec2<u32>(tab[r], tab[r + 1u]);
    let ax = lattice_axis(wx, f);
    let ay = lattice_axis(wy, f);
    let ofx = tab[r + 6u];
    let ofy = tab[r + 7u];
    let fx = ax.x + ofx;
    let fy = ay.x + ofy;
    let carry_x = select(0u, 1u, fx < ax.x);
    let carry_y = select(0u, 1u, fy < ay.x);
    let cx = cell_add(cell_add(vec2<u32>(ax.y, ax.z), vec2<u32>(tab[r + 2u], tab[r + 3u])), vec2<u32>(carry_x, 0u));
    let cy = cell_add(cell_add(vec2<u32>(ay.y, ay.z), vec2<u32>(tab[r + 4u], tab[r + 5u])), vec2<u32>(carry_y, 0u));
    return LPos(cx, cy, fx, fy);
}

// ---- bases (noise::value, noise::gradient, noise::simplex) ----------------------------------

fn quintic(t: f32) -> f32 {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

fn hash_at(seed: vec2<u32>, salt: u32, round: u32, cx: vec2<u32>, cy: vec2<u32>) -> u32 {
    return terrane_hash(seed, salt, cx, cy, round);
}

fn value2(seed: vec2<u32>, salt: u32, round: u32, p: LPos) -> f32 {
    let cx1 = cell_add(p.cx, vec2<u32>(1u, 0u));
    let cy1 = cell_add(p.cy, vec2<u32>(1u, 0u));
    let a = terrane_to_signed(hash_at(seed, salt, round, p.cx, p.cy));
    let b = terrane_to_signed(hash_at(seed, salt, round, cx1, p.cy));
    let c = terrane_to_signed(hash_at(seed, salt, round, p.cx, cy1));
    let d = terrane_to_signed(hash_at(seed, salt, round, cx1, cy1));
    let tx = frac_t(p.fx);
    let ty = frac_t(p.fy);
    let ux = quintic(tx);
    let uy = quintic(ty);
    let k1 = b - a;
    let k2 = c - a;
    let k3 = a - b - c + d;
    return a + k1 * ux + k2 * uy + k3 * ux * uy;
}

fn gradient2(seed: vec2<u32>, salt: u32, round: u32, p: LPos) -> f32 {
    let cx1 = cell_add(p.cx, vec2<u32>(1u, 0u));
    let cy1 = cell_add(p.cy, vec2<u32>(1u, 0u));
    let g00 = dir2(hash_at(seed, salt, round, p.cx, p.cy));
    let g10 = dir2(hash_at(seed, salt, round, cx1, p.cy));
    let g01 = dir2(hash_at(seed, salt, round, p.cx, cy1));
    let g11 = dir2(hash_at(seed, salt, round, cx1, cy1));
    let tx = frac_t(p.fx);
    let ty = frac_t(p.fy);
    let n00 = g00.x * tx + g00.y * ty;
    let n10 = g10.x * (tx - 1.0) + g10.y * ty;
    let n01 = g01.x * tx + g01.y * (ty - 1.0);
    let n11 = g11.x * (tx - 1.0) + g11.y * (ty - 1.0);
    let ux = quintic(tx);
    let uy = quintic(ty);
    let k1 = n10 - n00;
    let k2 = n01 - n00;
    let k3 = n00 - n10 - n01 + n11;
    let v = n00 + k1 * ux + k2 * uy + k3 * ux * uy;
    return v * hf(H_GRADIENT_SCALE);
}

fn simplex_corner(g: vec2<f32>, x: f32, y: f32) -> f32 {
    let t = 0.5 - x * x - y * y;
    if (t <= 0.0) {
        return 0.0;
    }
    let t2 = t * t;
    let t4 = t2 * t2;
    let gd = g.x * x + g.y * y;
    return t4 * gd;
}

fn simplex2(seed: vec2<u32>, salt: u32, round: u32, p: LPos) -> f32 {
    // skew (simplex steps 1-5) on 128-bit words
    let x = w_from_cell_frac(p.cx, p.fx);
    let y = w_from_cell_frac(p.cy, p.fy);
    let s = w_sar32(w_mul_u32(w_add(x, y), F2_Q));
    let xs = w_add(x, s);
    let ys = w_add(y, s);
    let i = vec2<u32>(xs.y, xs.z);
    let j = vec2<u32>(ys.y, ys.z);
    let t = w_mul_u32(w_add(w_from_cell(i), w_from_cell(j)), G2_Q);
    let qx = w_add(w_sub(x, vec4<u32>(0u, i.x, i.y, sign_word(i.y))), t);
    let qy = w_add(w_sub(y, vec4<u32>(0u, j.x, j.y, sign_word(j.y))), t);
    let lower = w_gt(qx, qy);
    let x0 = small_to_f32(qx);
    let y0 = small_to_f32(qy);
    // corners (step 6)
    let i1c = cell_add(i, vec2<u32>(1u, 0u));
    let j1c = cell_add(j, vec2<u32>(1u, 0u));
    var hm: u32;
    if (lower) {
        hm = hash_at(seed, salt, round, i1c, j);
    } else {
        hm = hash_at(seed, salt, round, i, j1c);
    }
    let g0 = dir2(hash_at(seed, salt, round, i, j));
    let g1 = dir2(hm);
    let g2 = dir2(hash_at(seed, salt, round, i1c, j1c));
    let gg = hf(H_G2);
    let i1 = select(0.0, 1.0, lower);
    let j1 = 1.0 - i1;
    let x1 = x0 - i1 + gg;
    let y1 = y0 - j1 + gg;
    let x2 = x0 - 1.0 + 2.0 * gg;
    let y2 = y0 - 1.0 + 2.0 * gg;
    let n0 = simplex_corner(g0, x0, y0);
    let n1 = simplex_corner(g1, x1, y1);
    let n2 = simplex_corner(g2, x2, y2);
    return hf(H_SIMPLEX_SCALE) * (n0 + n1 + n2);
}

// ---- fractal sums (noise::fbm, `FbmPlan::eval`) ---------------------------------------------

// basis: 0 value, 1 gradient, 2 simplex. mode: 0 standard, 1 ridged, 2 billow. bias: the mean
// of the faded octaves (`FbmPlan::bias`), added only when not 0, as on the CPU.
fn fbm(first: u32, count: u32, basis: u32, mode: u32, norm: f32, bias: f32, wx: vec2<u32>, wy: vec2<u32>) -> f32 {
    var v: f32 = 0.0;
    for (var k: u32 = 0u; k < count; k = k + 1u) {
        let r = TAB_OCTAVES + (first + k) * REC;
        let p = octave_lattice(r, wx, wy);
        let seed = vec2<u32>(tab[r + 8u], tab[r + 9u]);
        let salt = tab[r + 10u];
        let round = tab[r + 11u];
        let amp = bitcast<f32>(tab[r + 12u]);
        var s: f32;
        if (basis == 0u) {
            s = value2(seed, salt, round, p);
        } else if (basis == 1u) {
            s = gradient2(seed, salt, round, p);
        } else {
            s = simplex2(seed, salt, round, p);
        }
        if (mode == 1u) {
            let rr = 1.0 - abs(s);
            v = v + amp * (2.0 * rr * rr - 1.0);
        } else if (mode == 2u) {
            v = v + amp * (2.0 * abs(s) - 1.0);
        } else {
            v = v + amp * s;
        }
    }
    if (bias != 0.0) {
        v = v + bias;
    }
    return v * norm;
}

// ---- cellular (noise::cellular, cellular2 at the base frequency, no octave offset) ----------

fn cell_unit(wx: vec2<u32>, wy: vec2<u32>) -> f32 {
    // the base octave record holds the frequency and the key; its offset is not used here
    let r = TAB_OCTAVES;
    let f = vec2<u32>(tab[r], tab[r + 1u]);
    let ax = lattice_axis(wx, f);
    let ay = lattice_axis(wy, f);
    let cx = vec2<u32>(ax.y, ax.z);
    let cy = vec2<u32>(ay.y, ay.z);
    let tx = frac_t(ax.x);
    let ty = frac_t(ay.x);
    let seed = vec2<u32>(tab[r + 8u], tab[r + 9u]);
    let salt = tab[r + 10u];
    let round = tab[r + 11u];
    let jit = hf(H_JITTER);
    let salt_y = hw(H_SALT_Y);
    var best: f32 = bitcast<f32>(0x7f800000u);
    var second: f32 = bitcast<f32>(0x7f800000u);
    for (var dj: i32 = -2; dj <= 2; dj = dj + 1) {
        let ccy = cell_add_i32(cy, dj);
        for (var di: i32 = -2; di <= 2; di = di + 1) {
            let ccx = cell_add_i32(cx, di);
            let h = hash_at(seed, salt, round, ccx, ccy);
            let ux = terrane_to_unit(h);
            let uy = terrane_to_unit(terrane_fmix(h ^ salt_y));
            let fpx = 0.5 + jit * (ux - 0.5);
            let fpy = 0.5 + jit * (uy - 0.5);
            let dvx = f32(di) + fpx - tx;
            let dvy = f32(dj) + fpy - ty;
            let d2 = dvx * dvx + dvy * dvy;
            if (d2 < best) {
                second = best;
                best = d2;
            } else if (d2 < second) {
                second = d2;
            }
        }
    }
    let f1 = sqrt(best);
    let f2 = sqrt(second);
    let cv = hw(H_CELL_VALUE);
    if (cv == 0u) {
        return min(f1, 1.0);
    } else if (cv == 1u) {
        return min(f2 * hf(H_CELL_F2_SCALE), 1.0);
    }
    return min(f2 - f1, 1.0);
}

// ---- entry ----------------------------------------------------------------------------------

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) {
        return;
    }
    let p = terrane_pixel(gid);
    let pxq = hcell(H_PXQ);
    let ix = cell_add(hcell(H_IX0), vec2<u32>(p.x, 0u));
    let iy = cell_add(hcell(H_IY0), vec2<u32>(p.y, 0u));
    var wx = pixel_center(ix, pxq);
    var wy = pixel_center(iy, pxq);
    let octaves = hw(H_OCTAVES);
    if (hw(H_WARP) != 0u) {
        let wo = hw(H_WARP_OCTAVES);
        let amp = hf(H_WARP_AMP);
        let dx = amp * fbm(octaves, wo, 1u, 0u, hf(H_WARP_NORM_X), 0.0, wx, wy);
        let dy = amp * fbm(octaves + wo, wo, 1u, 0u, hf(H_WARP_NORM_Y), 0.0, wx, wy);
        wx = cell_add(wx, q32_from_f32_signed(dx));
        wy = cell_add(wy, q32_from_f32_signed(dy));
    }
    let kind = hw(H_KIND);
    var u: f32;
    if (kind == 3u) {
        u = cell_unit(wx, wy);
    } else {
        let n = fbm(0u, octaves, hw(H_BASIS), kind, hf(H_NORM), hf(H_BIAS), wx, wy);
        u = 0.5 * n + 0.5;
    }
    let height = hf(H_BASE) + hf(H_AMPLITUDE) * u;
    out_height[terrane_index(p, terrane_strip.grid.x, 1u, 0u)] = height;
}
