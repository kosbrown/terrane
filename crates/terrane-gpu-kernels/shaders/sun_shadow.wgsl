// Terrane GPU kernel of `datamaps.sun_shadow` (owner GP8). Joined after the shared COMMON.
//
// Soft sun shadows as a per-sample march toward the sun (plan 2.10, GP8). The CPU reference is
// the sun sweep of `terrane_light::sun_sweep` (L1): it resamples the heights onto a sun-aligned
// lattice, runs a windowed running maximum along each lattice row and resamples the lit
// fraction back. Here every lattice sample marches on its own: it looks at the `window`
// samples up-sun of it on its lattice row and keeps, for each limb of the sun disc, the
// largest shadow height `h(k) - d * px * tan(limb)` (d = samples between occluder and sample).
// So the result is the CPU's, sample for sample, without the sequential sweep. Blocks of 8
// samples are skipped with a bound from a max mipmap of the heights (level 4, cells of 16 x 16
// px) when no sample of the block can raise either limb's maximum (Tevs, Ihrke and Seidel,
// "Maximum mipmaps for fast, accurate, and scalable dynamic height field rendering", I3D 2008).
// Beyond the window the shadow height comes from the coarse sweep of the context field (the
// coarse seed at the window's up-sun end), as on the CPU.
//
// Positions: a lattice sample (i, j) sits at world pixel coordinates i * a + j * b (pixel
// centres at integers). The host gives the exact products of every 64th lattice index (and of
// every 64th world pixel index, for the way back) as an integer part plus a fraction; the
// shader adds at most 63 steps in f32. So a position depends only on (i, j), never on the
// job's origin, and tiles give the same bits as the whole.
//
// Passes (entries), over one band (a block of output rows and columns):
//   lattice_lit   lit fraction of every lattice sample near the band (-1 where the sample has
//                 no height, the CPU's NaN);
//   resample      bilinear resampling of the lit fractions onto the band's output pixels.
// Only + - * /, floor, min, max, clamp (rule B4.2).

struct SunUniforms {
    // Lattice of the band: first sample (i, j) and size.
    lat_i0: i32,
    lat_j0: i32,
    lat_w: u32,
    lat_h: u32,
    // Position tables: first block and word offset (lattice i, lattice j, world x, world y).
    ti_b0: i32,
    off_ti: u32,
    tj_b0: i32,
    off_tj: u32,
    tx_b0: i32,
    off_tx: u32,
    ty_b0: i32,
    off_ty: u32,
    // Down-sun unit vector a and its left normal b (world pixels).
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    // Height field: world origin and size.
    h_x0: i32,
    h_y0: i32,
    h_w: u32,
    h_h: u32,
    // Max mipmap level 4: first cell and size; skip = 0 switches the skipping off.
    m_x0: i32,
    m_y0: i32,
    m_w: u32,
    m_h: u32,
    skip: u32,
    // Window in samples.
    window: u32,
    // px * tan(limb) and tan(limb) of the upper and lower limb; pixel size in metres.
    step_u: f32,
    step_l: f32,
    tan_u: f32,
    tan_l: f32,
    px: f32,
    // Coarse seed: on (1) or off, coarse size, fine / coarse pixel ratio, and per axis the
    // world pixel q and the offset o with coarse x = (wx - q) * r + o + (frac + 0.5) * r - 0.5.
    seed: u32,
    c_w: u32,
    c_h: u32,
    c_r: f32,
    c_qx: i32,
    c_qy: i32,
    c_ox: f32,
    c_oy: f32,
    // Band of output pixels: world origin, output width (row stride of the output buffer),
    // rows, and the first row in the output buffer.
    out_x0: i32,
    band_y0: i32,
    out_w: u32,
    band_rows: u32,
    out_row0: u32,
    // 1 when the whole sun disc is below the horizon: everything is in shadow.
    dark: u32,
    // Columns of the band and its first column in the output buffer.
    band_cols: u32,
    out_col0: u32,
};

@group(0) @binding(1) var<uniform> u: SunUniforms;
@group(0) @binding(2) var<storage, read> tab: array<u32>;
@group(0) @binding(3) var<storage, read> heights: array<u32>;
@group(0) @binding(4) var<storage, read> maxes: array<u32>;
@group(0) @binding(5) var<storage, read> coarse: array<f32>;
@group(0) @binding(6) var<storage, read_write> lat: array<f32>;
@group(0) @binding(7) var<storage, read_write> out_lit: array<f32>;

// Lattice indices (and world pixels) per entry of a position table.
const BLOCK: i32 = 64;
// Samples per skipped block and the max mipmap level of the bound (cells of 16 px).
const SKIP_SAMPLES: u32 = 8u;
const SKIP_SHIFT: u32 = 4u;
// "Nothing": far below any shadow height (the CPU's -inf).
const NONE: f32 = -3.0e38;
// The CPU's shadow height where nothing casts a shadow (sun_sweep::NO_SHADOW_M).
const NO_SHADOW_M: f32 = -1.0e9;
// Lit value of a lattice sample without a height.
const NO_SAMPLE: f32 = -1.0;
const EXP_BITS: u32 = 0x7f800000u;

// A world position: integer part and fraction in 0 ... 1 per axis.
struct Pos {
    i: vec2<i32>,
    f: vec2<f32>,
};

// A bilinear height: ok = false where a corner is outside the field or has no surface.
struct Height {
    ok: bool,
    v: f32,
};

// The dominant occluder of one limb: the largest shadow height, the occluder's height and
// distance in samples (d = 0: none found).
struct Limb {
    best: f32,
    hk: f32,
    d: u32,
};

fn is_finite_bits(b: u32) -> bool {
    return (b & EXP_BITS) != EXP_BITS;
}

// floor(a / b) for b > 0.
fn div_floor(a: i32, b: i32) -> i32 {
    let q = a / b;
    if (a - q * b < 0) {
        return q - 1;
    }
    return q;
}

fn normalized(i: vec2<i32>, f: vec2<f32>) -> Pos {
    let fl = floor(f);
    return Pos(i + vec2<i32>(fl), f - fl);
}

// Entry `n - b0` of a position table: the integer and fraction of two products.
fn table_entry(off: u32, b0: i32, n: i32) -> vec4<u32> {
    let e = off + 4u * u32(n - b0);
    return vec4<u32>(tab[e], tab[e + 1u], tab[e + 2u], tab[e + 3u]);
}

// World position of lattice sample (i, j): i * a + j * b.
fn lattice_pos(i: i32, j: i32) -> Pos {
    let bi = div_floor(i, BLOCK);
    let bj = div_floor(j, BLOCK);
    let ei = table_entry(u.off_ti, u.ti_b0, bi);
    let ej = table_entry(u.off_tj, u.tj_b0, bj);
    let di = f32(i - bi * BLOCK);
    let dj = f32(j - bj * BLOCK);
    let ii = vec2<i32>(bitcast<i32>(ei.x), bitcast<i32>(ei.z)) + vec2<i32>(bitcast<i32>(ej.x), bitcast<i32>(ej.z));
    let ff = vec2<f32>(bitcast<f32>(ei.y), bitcast<f32>(ei.w)) + vec2<f32>(bitcast<f32>(ej.y), bitcast<f32>(ej.w))
        + vec2<f32>(di * u.ax + dj * u.bx, di * u.ay + dj * u.by);
    return normalized(ii, ff);
}

// The position `d` samples up-sun of `p` on its lattice row: p - d * a.
fn up_sun(p: Pos, d: u32) -> Pos {
    let fd = f32(d);
    return normalized(p.i, p.f - vec2<f32>(fd * u.ax, fd * u.ay));
}

fn height_at(x: i32, y: i32) -> u32 {
    return heights[u32(y) * u.h_w + u32(x)];
}

// Bilinear height at a world position (the CPU's HeightSampler::bilinear_height).
fn bilinear(p: Pos) -> Height {
    let lx = p.i.x - u.h_x0;
    let ly = p.i.y - u.h_y0;
    if (lx < 0 || ly < 0 || lx + 1 >= i32(u.h_w) || ly + 1 >= i32(u.h_h)) {
        return Height(false, 0.0);
    }
    let a = height_at(lx, ly);
    let b = height_at(lx + 1, ly);
    let c = height_at(lx, ly + 1);
    let d = height_at(lx + 1, ly + 1);
    if (!(is_finite_bits(a) && is_finite_bits(b) && is_finite_bits(c) && is_finite_bits(d))) {
        return Height(false, 0.0);
    }
    let tx = p.f.x;
    let ty = p.f.y;
    let v = (bitcast<f32>(a) * (1.0 - tx) + bitcast<f32>(b) * tx) * (1.0 - ty)
        + (bitcast<f32>(c) * (1.0 - tx) + bitcast<f32>(d) * tx) * ty;
    return Height(true, v);
}

// An upper bound of every bilinear height between two positions (the cells of the max mipmap
// that cover their bounding box, grown by the bilinear corner and one pixel); NONE where the
// box holds no surface.
fn box_max(p: Pos, q: Pos) -> f32 {
    let lo = min(p.i, q.i) - vec2<i32>(1, 1);
    let hi = max(p.i, q.i) + vec2<i32>(2, 2);
    let c0 = max(lo >> vec2<u32>(SKIP_SHIFT, SKIP_SHIFT), vec2<i32>(u.m_x0, u.m_y0));
    let c1 = min(hi >> vec2<u32>(SKIP_SHIFT, SKIP_SHIFT), vec2<i32>(u.m_x0 + i32(u.m_w) - 1, u.m_y0 + i32(u.m_h) - 1));
    var m: f32 = NONE;
    for (var cy = c0.y; cy <= c1.y; cy = cy + 1) {
        for (var cx = c0.x; cx <= c1.x; cx = cx + 1) {
            let b = maxes[u32(cy - u.m_y0) * u.m_w + u32(cx - u.m_x0)];
            if (is_finite_bits(b)) {
                m = max(m, bitcast<f32>(b));
            }
        }
    }
    return m;
}

// The largest shadow height `bound - d * step` of a block of samples d0 ..= d1 with heights at
// most `m`.
fn block_bound(m: f32, d0: u32, d1: u32, step: f32) -> f32 {
    if (step >= 0.0) {
        return m - f32(d0) * step;
    }
    return m - f32(d1) * step;
}

// Adds sample `d` with height `hk` to a limb (strictly larger only: on a tie the nearer
// occluder stays, as the CPU's monotonic deque keeps the newest of equal maxima).
fn add_sample(l: Limb, hk: f32, d: u32, step: f32) -> Limb {
    let g = hk - f32(d) * step;
    if (g > l.best) {
        return Limb(g, hk, d);
    }
    return l;
}

// The coarse sweep's shadow heights (upper, lower limb) at a world position (the CPU's
// CoarseShadow::seed); NO_SHADOW_M outside the coarse field.
fn coarse_seed(p: Pos) -> vec2<f32> {
    let fx = f32(p.i.x - u.c_qx) * u.c_r + u.c_ox + (p.f.x + 0.5) * u.c_r - 0.5;
    let fy = f32(p.i.y - u.c_qy) * u.c_r + u.c_oy + (p.f.y + 0.5) * u.c_r - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    if (x0 < 0.0 || y0 < 0.0 || x0 + 1.0 >= f32(u.c_w) || y0 + 1.0 >= f32(u.c_h)) {
        return vec2<f32>(NO_SHADOW_M, NO_SHADOW_M);
    }
    let tx = fx - x0;
    let ty = fy - y0;
    let i = (u32(y0) * u.c_w + u32(x0)) * 2u;
    let r = u.c_w * 2u;
    let top = coarse_pair(i) * (1.0 - tx) + coarse_pair(i + 2u) * tx;
    let bot = coarse_pair(i + r) * (1.0 - tx) + coarse_pair(i + r + 2u) * tx;
    return top * (1.0 - ty) + bot * ty;
}

fn coarse_pair(i: u32) -> vec2<f32> {
    return vec2<f32>(coarse[i], coarse[i + 1u]);
}

// Tangent of the elevation of a limb's dominant occluder seen from height h.
fn occluder_tan(l: Limb, h: f32) -> f32 {
    return (l.hk - h) / (f32(l.d) * u.px);
}

// The CPU's lit_fraction and partial_lit: 1 above the lower limb's shadow, 0 below the upper
// limb's, else the visible part of the disc above the higher dominant occluder (or the height
// interpolation where the coarse seed dominates the lower limb).
fn lit_fraction(du: f32, dl: f32, occ_u: bool, t_u: f32, occ_l: bool, t_l: f32) -> f32 {
    if (dl >= 0.0) {
        return 1.0;
    }
    if (du <= 0.0) {
        return 0.0;
    }
    if (occ_l && u.tan_u > u.tan_l) {
        var t = t_l;
        if (occ_u) {
            t = max(t_u, t_l);
        }
        return clamp((u.tan_u - t) / (u.tan_u - u.tan_l), 0.0, 1.0);
    }
    return du / (du - dl);
}

// True if world position p lies within 2 px of the band's output pixels (the samples the
// resampling reads).
fn near_band(p: Pos) -> bool {
    let x = p.i.x - u.out_x0;
    let y = p.i.y - u.band_y0;
    return x >= -2 && y >= -2 && x <= i32(u.band_cols) + 1 && y <= i32(u.band_rows) + 1;
}

// The lit fraction of one lattice sample.
fn sample_lit(p: Pos) -> f32 {
    let h = bilinear(p);
    if (!h.ok) {
        return NO_SAMPLE;
    }
    var lu = Limb(NONE, 0.0, 0u);
    var ll = Limb(NONE, 0.0, 0u);
    for (var d0 = 1u; d0 <= u.window; d0 = d0 + SKIP_SAMPLES) {
        let d1 = min(d0 + SKIP_SAMPLES - 1u, u.window);
        if (u.skip == 1u) {
            let m = box_max(up_sun(p, d0), up_sun(p, d1));
            if (block_bound(m, d0, d1, u.step_u) <= lu.best
                && block_bound(m, d0, d1, u.step_l) <= ll.best) {
                continue;
            }
        }
        for (var d = d0; d <= d1; d = d + 1u) {
            let hk = bilinear(up_sun(p, d));
            if (!hk.ok) {
                continue;
            }
            lu = add_sample(lu, hk.v, d, u.step_u);
            ll = add_sample(ll, hk.v, d, u.step_l);
        }
    }
    var s_u = lu.best;
    var s_l = ll.best;
    var occ_u = lu.d > 0u;
    var occ_l = ll.d > 0u;
    if (u.seed == 1u) {
        let w = f32(u.window);
        let sd = coarse_seed(up_sun(p, u.window));
        s_u = max(lu.best, sd.x - w * u.step_u);
        s_l = max(ll.best, sd.y - w * u.step_l);
        occ_u = occ_u && lu.best >= s_u;
        occ_l = occ_l && ll.best >= s_l;
    }
    return lit_fraction(h.v - s_u, h.v - s_l, occ_u, occluder_tan(lu, h.v), occ_l, occluder_tan(ll, h.v));
}

@compute @workgroup_size(8, 8, 1)
fn lattice_lit(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let q = terrane_pixel(gid);
    let p = lattice_pos(u.lat_i0 + i32(q.x), u.lat_j0 + i32(q.y));
    var v = NO_SAMPLE;
    if (near_band(p)) {
        v = sample_lit(p);
    }
    lat[q.y * u.lat_w + q.x] = v;
}

// Lattice coordinate (integer and fraction) of world pixel (wx, wy) along a (c = 0) or b
// (c = 1): the table holds the products of every 64th world pixel.
fn lattice_coord(wx: i32, wy: i32, c: u32) -> Pos {
    let bx = div_floor(wx, BLOCK);
    let by = div_floor(wy, BLOCK);
    let ex = table_entry(u.off_tx, u.tx_b0, bx);
    let ey = table_entry(u.off_ty, u.ty_b0, by);
    let dx = f32(wx - bx * BLOCK);
    let dy = f32(wy - by * BLOCK);
    var ii: i32;
    var ff: f32;
    if (c == 0u) {
        ii = bitcast<i32>(ex.x) + bitcast<i32>(ey.x);
        ff = bitcast<f32>(ex.y) + bitcast<f32>(ey.y) + (dx * u.ax + dy * u.ay);
    } else {
        ii = bitcast<i32>(ex.z) + bitcast<i32>(ey.z);
        ff = bitcast<f32>(ex.w) + bitcast<f32>(ey.w) + (dx * u.bx + dy * u.by);
    }
    let fl = floor(ff);
    return Pos(vec2<i32>(ii + i32(fl), 0), vec2<f32>(ff - fl, 0.0));
}

@compute @workgroup_size(8, 8, 1)
fn resample(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let q = terrane_pixel(gid);
    let o = (u.out_row0 + q.y) * u.out_w + u.out_col0 + q.x;
    if (u.dark == 1u) {
        out_lit[o] = 0.0;
        return;
    }
    let wx = u.out_x0 + i32(q.x);
    let wy = u.band_y0 + i32(q.y);
    let fi = lattice_coord(wx, wy, 0u);
    let fj = lattice_coord(wx, wy, 1u);
    let ti = fi.f.x;
    let tj = fj.f.x;
    var acc: f32 = 0.0;
    var wsum: f32 = 0.0;
    for (var dj = 0; dj < 2; dj = dj + 1) {
        let wj = select(tj, 1.0 - tj, dj == 0);
        for (var di = 0; di < 2; di = di + 1) {
            let wi = select(ti, 1.0 - ti, di == 0);
            let wgt = wi * wj;
            if (wgt <= 0.0) {
                continue;
            }
            let ii = fi.i.x + di - u.lat_i0;
            let jj = fj.i.x + dj - u.lat_j0;
            if (ii < 0 || jj < 0 || ii >= i32(u.lat_w) || jj >= i32(u.lat_h)) {
                continue;
            }
            let v = lat[u32(jj) * u.lat_w + u32(ii)];
            if (v < 0.0) {
                continue;
            }
            wsum = wsum + wgt;
            acc = acc + wgt * v;
        }
    }
    var lit: f32 = 1.0;
    if (wsum > 0.0) {
        lit = acc / wsum;
    }
    out_lit[o] = lit;
}
