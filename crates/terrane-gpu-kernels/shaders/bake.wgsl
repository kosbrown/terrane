// Terrane GPU kernel of `render.light_bake` (owner GP8). Two shaders in one file, cut at the
// marker line below by the host (`terrane_gpu_kernels::bake`):
//
// 1. Bent normal passes, joined after COMMON and the horizon scan of GP5 (`horizon.wgsl`):
//    the light bake runs GP5's far-direction pass, blur and upsampling unchanged for the sky
//    visibility, and these entries add the bent normal of `terrane_light::horizon` (L1):
//      near_scan_bent   GP5's near_scan (one near direction, the visibility sum in the CPU's
//                       order) plus the bent-normal sum w * (cos(tb) d, sin(tb)) of that
//                       direction, tb = (atan(s) + pi / 2) / 2, w = 1 / (1 + s^2);
//      blur_bent        the 5 x 5 depth-aware blur of the bent normal (GP5's weights);
//      upsample_bent    depth-aware bilinear upsampling and normalisation, RGBA rows.
//    cos(tb) and sin(tb) come from half-angle identities with sin(atan(s)) = s / sqrt(1 + s^2),
//    so only sqrt is needed (rule B4.2). The raw and blurred bent normals live in the tail of
//    GP5's far-slope buffer (binding 5); the table words after the blur taps give their
//    offsets. The bent normal is used as in Landis, "Production-ready global illumination",
//    SIGGRAPH 2002 course 16.
// 2. The bounce gather (alone, after COMMON): the CPU's `Gather` of `terrane_light::bake`
//    (Mayaux, "Horizon-based indirect lighting", GPU Zen 2018; Jimenez et al., "Practical
//    real-time strategies for accurate indirect occlusion", 2016). Along 16 fixed azimuths a
//    march keeps the largest slope; when a step raises it from s0 to s1, the band of the sky
//    it hides, weight 1 / (1 + s0^2) - 1 / (1 + s1^2), sees the radiance of the terrain at
//    that step. Then the depth-aware bilinear upsampling of the gather lattice.

@group(0) @binding(9) var<storage, read_write> bent_out: array<f32>;

// Channels of a bent normal in the tail of the far buffer, and of an output pixel (RGBA).
const BENT_CH: u32 = 3u;
const BENT_OUT_CH: u32 = 4u;
// A bent normal shorter than this has no direction (terrane_light's MIN_NORMAL_LEN).
const MIN_NORMAL_LEN: f32 = 1e-12;

// Word offsets in `far` of the raw and of the blurred bent normals (table words after the taps).
fn bent_raw_base() -> u32 {
    return tab[u.off_taps + BLUR_TAPS];
}

fn bent_blur_base() -> u32 {
    return tab[u.off_taps + BLUR_TAPS + 1u];
}

@compute @workgroup_size(8, 8, 1)
fn near_scan_bent(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let q = raw_point(terrane_pixel(gid));
    let b = bent_raw_base() + q.index * BENT_CH;
    if (raw[q.index * RAW_CH + 1u] == 0.0) {
        // no height: open sky, the normal straight up (the CPU's write_open_sky)
        far[b] = 0.0;
        far[b + 1u] = 0.0;
        far[b + 2u] = 1.0;
        return;
    }
    let h0 = raw[q.index * RAW_CH + 2u];
    let rot = rotation(q.gx, q.gy);
    let d = direction(u.off_near, rot, u.near_n, u.dir);
    let near = march(q.wx, q.wy, h0, d, 0u, u.near_end);
    let j = tab[u.off_n2f + rot * u.near_n + u.dir];
    let s = max(near, far[q.index * FAR_DIRS + j]);
    let w = 1.0 / (1.0 + s * s);
    var acc = w;
    if (u.dir > 0u) {
        acc = raw[q.index * RAW_CH] + acc;
    }
    if (u.dir + 1u == u.near_n) {
        acc = acc / f32(u.near_n);
    }
    raw[q.index * RAW_CH] = acc;
    // sin and cos of tb = (e + pi / 2) / 2 with sin(e) = s / sqrt(1 + s^2), s >= 0
    let se = s / sqrt(1.0 + s * s);
    let sb = sqrt((1.0 + se) * 0.5);
    let cb = sqrt((1.0 - se) * 0.5);
    var v = vec3<f32>(w * cb * d.x, w * cb * d.y, w * sb);
    if (u.dir > 0u) {
        v = vec3<f32>(far[b], far[b + 1u], far[b + 2u]) + v;
    }
    far[b] = v.x;
    far[b + 1u] = v.y;
    far[b + 2u] = v.z;
}

@compute @workgroup_size(8, 8, 1)
fn blur_bent(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let bw = u.raw_w - 4u;
    let o = bent_blur_base() + (p.y * bw + p.x) * BENT_CH;
    let ci = (p.y + 2u) * u.raw_w + p.x + 2u;
    let cb = bent_raw_base() + ci * BENT_CH;
    if (raw[ci * RAW_CH + 1u] == 0.0) {
        far[o] = far[cb];
        far[o + 1u] = far[cb + 1u];
        far[o + 2u] = far[cb + 2u];
        return;
    }
    let hc = raw[ci * RAW_CH + 2u];
    var acc = vec3<f32>(0.0, 0.0, 0.0);
    var wsum: f32 = 0.0;
    for (var j = 0u; j < BLUR_TAPS; j = j + 1u) {
        for (var i = 0u; i < BLUR_TAPS; i = i + 1u) {
            let n = (p.y + j) * u.raw_w + p.x + i;
            if (raw[n * RAW_CH + 1u] == 0.0) {
                continue;
            }
            let dh = (raw[n * RAW_CH + 2u] - hc) / u.sigma;
            let w = tab_f32(u.off_taps + i) * tab_f32(u.off_taps + j) / (1.0 + dh * dh);
            wsum = wsum + w;
            let nb = bent_raw_base() + n * BENT_CH;
            acc = acc + w * vec3<f32>(far[nb], far[nb + 1u], far[nb + 2u]);
        }
    }
    let v = acc / wsum;
    far[o] = v.x;
    far[o + 1u] = v.y;
    far[o + 2u] = v.z;
}

@compute @workgroup_size(8, 8, 1)
fn upsample_bent(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let wx = u.out_x0 + i32(p.x);
    let wy = u.out_y0 + i32(p.y);
    let hb = fine_height_bits(wx, wy);
    let ph = select(0.0, bitcast<f32>(hb.y), hb.x == 1u);
    let s = u.stride;
    let gx0 = div_floor(wx, s);
    let gy0 = div_floor(wy, s);
    let tx = f32(wx - gx0 * s) / f32(s);
    let ty = f32(wy - gy0 * s) / f32(s);
    let bx = gx0 - (u.band_gx0 + BLUR_RADIUS);
    let by = gy0 - (u.band_gy0 + BLUR_RADIUS);
    let bw = i32(u.raw_w) - 2 * BLUR_RADIUS;
    var acc = vec3<f32>(0.0, 0.0, 0.0);
    var wsum: f32 = 0.0;
    for (var j = 0; j < 2; j = j + 1) {
        let wyb = select(ty, 1.0 - ty, j == 0);
        for (var i = 0; i < 2; i = i + 1) {
            let wxb = select(tx, 1.0 - tx, i == 0);
            let wb = wxb * wyb;
            if (wb == 0.0) {
                continue;
            }
            let n = u32((by + j) * bw + bx + i);
            if (blurred[n * RAW_CH + 1u] == 0.0) {
                continue;
            }
            let dh = (blurred[n * RAW_CH + 2u] - ph) / u.sigma;
            let w = wb / (1.0 + dh * dh);
            wsum = wsum + w;
            let nb = bent_blur_base() + n * BENT_CH;
            acc = acc + w * vec3<f32>(far[nb], far[nb + 1u], far[nb + 2u]);
        }
    }
    var v = vec3<f32>(0.0, 0.0, 1.0);
    if (wsum > 0.0) {
        v = acc / wsum;
    }
    let l = sqrt(v.x * v.x + v.y * v.y + v.z * v.z);
    var nrm = vec3<f32>(0.0, 0.0, 1.0);
    if (l > MIN_NORMAL_LEN) {
        nrm = vec3<f32>(v.x / l, v.y / l, v.z / l);
    }
    let o = ((u.out_row0 + p.y) * u.out_w + p.x) * BENT_OUT_CH;
    bent_out[o] = nrm.x;
    bent_out[o + 1u] = nrm.y;
    bent_out[o + 2u] = nrm.z;
    bent_out[o + 3u] = 0.0;
}

// ==== bounce gather ====

struct GatherUniforms {
    // Gather lattice: world pixel of point (0, 0), spacing, size.
    lat_x0: i32,
    lat_y0: i32,
    stride: i32,
    cols: u32,
    rows: u32,
    // Height field (one channel): world origin and size.
    h_x0: i32,
    h_y0: i32,
    h_w: u32,
    h_h: u32,
    // Radiance field (RGBA): world origin and size.
    r_x0: i32,
    r_y0: i32,
    r_w: u32,
    r_h: u32,
    // Steps of the march (distances in pixels, from the table), pixel size in metres.
    n_steps: u32,
    px: f32,
    // Depth sigma of the upsampling, metres.
    sigma: f32,
    // Target region: world origin and width.
    t_x0: i32,
    t_y0: i32,
    t_w: u32,
    // pi / number of azimuths.
    scale: f32,
};

@group(0) @binding(1) var<uniform> g: GatherUniforms;
@group(0) @binding(2) var<storage, read> gtab: array<f32>;
@group(0) @binding(3) var<storage, read> gheight: array<f32>;
@group(0) @binding(4) var<storage, read> radiance: array<f32>;
@group(0) @binding(5) var<storage, read_write> values: array<f32>;
@group(0) @binding(6) var<storage, read_write> irr_out: array<f32>;

// Number of fixed azimuths (terrane_light::bake's BOUNCE_DIRS); their unit vectors follow the
// step distances in the table.
const GATHER_DIRS: u32 = 16u;
// Channels of a gather value and of a radiance or output pixel.
const VALUE_CH: u32 = 3u;
const RGBA: u32 = 4u;

fn floor_div(a: i32, b: i32) -> i32 {
    let q = a / b;
    if (a - q * b < 0) {
        return q - 1;
    }
    return q;
}

fn lerp1(a: f32, b: f32, t: f32) -> f32 {
    return a + (b - a) * t;
}

// The height at world pixel (wx, wy), clamped into the field (the CPU's world_height).
fn height_clamped(wx: i32, wy: i32) -> f32 {
    let x = clamp(wx - g.h_x0, 0, i32(g.h_w) - 1);
    let y = clamp(wy - g.h_y0, 0, i32(g.h_h) - 1);
    return gheight[u32(y) * g.h_w + u32(x)];
}

fn radiance_clamped(lx: i32, ly: i32) -> vec3<f32> {
    let x = clamp(lx, 0, i32(g.r_w) - 1);
    let y = clamp(ly, 0, i32(g.r_h) - 1);
    let i = (u32(y) * g.r_w + u32(x)) * RGBA;
    return vec3<f32>(radiance[i], radiance[i + 1u], radiance[i + 2u]);
}

// Bilinear height at offset (ox, oy) from world pixel (wx, wy), clamped (the CPU's bilinear).
fn height_bilinear(wx: i32, wy: i32, ox: f32, oy: f32) -> f32 {
    let fx = floor(ox);
    let fy = floor(oy);
    let ix = wx + i32(fx);
    let iy = wy + i32(fy);
    let tx = ox - fx;
    let ty = oy - fy;
    let a = lerp1(height_clamped(ix, iy), height_clamped(ix + 1, iy), tx);
    let b = lerp1(height_clamped(ix, iy + 1), height_clamped(ix + 1, iy + 1), tx);
    return lerp1(a, b, ty);
}

fn radiance_bilinear(wx: i32, wy: i32, ox: f32, oy: f32) -> vec3<f32> {
    let fx = floor(ox);
    let fy = floor(oy);
    let lx = wx - g.r_x0 + i32(fx);
    let ly = wy - g.r_y0 + i32(fy);
    let tx = ox - fx;
    let ty = oy - fy;
    let p00 = radiance_clamped(lx, ly);
    let p10 = radiance_clamped(lx + 1, ly);
    let p01 = radiance_clamped(lx, ly + 1);
    let p11 = radiance_clamped(lx + 1, ly + 1);
    let a = p00 + (p10 - p00) * tx;
    let b = p01 + (p11 - p01) * tx;
    return a + (b - a) * ty;
}

@compute @workgroup_size(8, 8, 1)
fn gather(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let wx = g.lat_x0 + i32(p.x) * g.stride;
    let wy = g.lat_y0 + i32(p.y) * g.stride;
    let h0 = height_clamped(wx, wy);
    var acc = vec3<f32>(0.0, 0.0, 0.0);
    for (var k = 0u; k < GATHER_DIRS; k = k + 1u) {
        let dx = gtab[g.n_steps + 2u * k];
        let dy = gtab[g.n_steps + 2u * k + 1u];
        var max_slope: f32 = 0.0;
        for (var s = 0u; s < g.n_steps; s = s + 1u) {
            let d = gtab[s];
            let ox = d * dx;
            let oy = d * dy;
            let slope = (height_bilinear(wx, wy, ox, oy) - h0) / (d * g.px);
            if (slope <= max_slope) {
                continue;
            }
            let weight = 1.0 / (1.0 + max_slope * max_slope) - 1.0 / (1.0 + slope * slope);
            acc = acc + weight * radiance_bilinear(wx, wy, ox, oy);
            max_slope = slope;
        }
    }
    let o = (p.y * g.cols + p.x) * VALUE_CH;
    values[o] = acc.x * g.scale;
    values[o + 1u] = acc.y * g.scale;
    values[o + 2u] = acc.z * g.scale;
}

fn gather_value(i: i32, j: i32) -> vec3<f32> {
    let o = (u32(j) * g.cols + u32(i)) * VALUE_CH;
    return vec3<f32>(values[o], values[o + 1u], values[o + 2u]);
}

// One corner of the depth-aware blend: lattice point (i, j) with bilinear weight wb.
fn blend_corner(i: i32, j: i32, wb: f32, h0: f32) -> vec4<f32> {
    if (wb == 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let sx = g.lat_x0 + i * g.stride;
    let sy = g.lat_y0 + j * g.stride;
    let dh = (height_clamped(sx, sy) - h0) / g.sigma;
    let wgt = wb / (1.0 + dh * dh);
    return vec4<f32>(wgt * gather_value(i, j), wgt);
}

@compute @workgroup_size(8, 8, 1)
fn gather_upsample(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let wx = g.t_x0 + i32(p.x);
    let wy = g.t_y0 + i32(p.y);
    let s = g.stride;
    let i = floor_div(wx - g.lat_x0, s);
    let j = floor_div(wy - g.lat_y0, s);
    let fx = f32((wx - g.lat_x0) - i * s) / f32(s);
    let fy = f32((wy - g.lat_y0) - j * s) / f32(s);
    let h0 = height_clamped(wx, wy);
    // the CPU's order: (0, 0), (1, 0), (0, 1), (1, 1)
    var acc = blend_corner(i, j, (1.0 - fx) * (1.0 - fy), h0);
    acc = acc + blend_corner(i + 1, j, fx * (1.0 - fy), h0);
    acc = acc + blend_corner(i, j + 1, (1.0 - fx) * fy, h0);
    acc = acc + blend_corner(i + 1, j + 1, fx * fy, h0);
    let o = (p.y * g.t_w + p.x) * RGBA;
    irr_out[o] = acc.x / acc.w;
    irr_out[o + 1u] = acc.y / acc.w;
    irr_out[o + 2u] = acc.z / acc.w;
    irr_out[o + 3u] = 0.0;
}
