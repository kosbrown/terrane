// Terrane GPU kernel of `datamaps.occlusion` (owner GP5). Joined after the shared COMMON.
//
// The horizon scan of `terrane_light::horizon` (L1, plan 2.6), read in its module docs: per
// sample point and azimuth a march with growing steps (the `STEPS` table) keeps the largest
// slope (h - h0) / d; the sky visibility of a direction is 1 / (1 + s^2) (cos^2 of the horizon
// elevation) and `ao` is the mean over the near directions. Method after Bavoil, Sainz and
// Dimitrov, "Image-space horizon-based ambient occlusion" (SIGGRAPH 2008 talk), on a height
// field with a maximum mipmap for the far steps (Tevs, Ihrke and Seidel, "Maximum mipmaps for
// fast, accurate, and scalable dynamic height field rendering", I3D 2008).
//
// Every table comes from the host, built by the CPU code of terrane-light: step distances and
// levels, direction vectors of the 16 interleaved rotations (f32 bits), the nearest far
// direction of each near one, the coarse pyramid level of each step level, the blur taps and the
// headers of the max-pyramid levels. Heights are uploaded as f32 bits; a level value whose
// exponent bits are all ones (the CPU pyramid's -inf for "no surface") is tested on the bits
// and never takes part in arithmetic.
//
// Passes (entries), all over a band of rows of the sample grid (the host cuts the grid into
// bands that fit the buffer limits, and the runtime cuts each dispatch into row strips):
//   far_scan    one far direction (`u.dir`) of every raw sample; direction 0 also writes the
//               sample's height and validity;
//   near_scan   one near direction (`u.dir`), combined with the nearest far direction, added to
//               the running sum of the visibility (the CPU's order); the last one divides;
//   blur_band   the 5 x 5 depth-aware blur of the visibility;
//   upsample    depth-aware bilinear upsampling onto the output rows of the band, clamped.
// World pixel and cell indices are i32 (the host checks they fit), never f32 coordinates.

struct HorizonUniforms {
    // Sample spacing in base pixels (1 full resolution, 2 half resolution).
    stride: i32,
    // World sample index of the first raw sample of the band.
    band_gx0: i32,
    band_gy0: i32,
    // Raw samples of the band (the blurred band is 2 smaller on every side).
    raw_w: u32,
    raw_h: u32,
    // Direction of this dispatch (far_scan, near_scan).
    dir: u32,
    near_n: u32,
    // Step ranges: far steps far_start..far_end, near steps 0..near_end.
    far_start: u32,
    far_end: u32,
    near_end: u32,
    // Full-resolution march limit in base pixels.
    fine_radius: f32,
    // Base pixel size in metres.
    px_m: f32,
    // Coarse pixel size in base pixels; 0 = no coarse field.
    coarse_factor: i32,
    // Levels in the fine and coarse level buffers.
    n_fine: u32,
    n_coarse: u32,
    // Depth sigma of the blur and the upsampling, metres.
    sigma: f32,
    // World pixel of the first output pixel of the band, and the output width.
    out_x0: i32,
    out_y0: i32,
    out_w: u32,
    // Row of the band's first output pixel in the output buffer.
    out_row0: u32,
    // Word offsets of the tables in `tab`.
    off_steps: u32,
    off_coarse_level: u32,
    off_near: u32,
    off_far: u32,
    off_n2f: u32,
    off_fine_hdr: u32,
    off_coarse_hdr: u32,
    off_taps: u32,
};

@group(0) @binding(1) var<uniform> u: HorizonUniforms;
@group(0) @binding(2) var<storage, read> tab: array<u32>;
@group(0) @binding(3) var<storage, read> fine: array<u32>;
@group(0) @binding(4) var<storage, read> coarse: array<u32>;
@group(0) @binding(5) var<storage, read_write> far: array<f32>;
@group(0) @binding(6) var<storage, read_write> raw: array<f32>;
@group(0) @binding(7) var<storage, read_write> blurred: array<f32>;
@group(0) @binding(8) var<storage, read_write> out_ao: array<f32>;

// Number of far directions (terrane_light::horizon::FAR_DIRS).
const FAR_DIRS: u32 = 8u;
// Channels of a raw and of a blurred sample: visibility, validity, height.
const RAW_CH: u32 = 3u;
// Words of a level header: offset, x0, y0, w, h, full x min, full x max, full y min, full y max.
const LEVEL_WORDS: u32 = 9u;
// Half width of the blur in samples and the number of taps per axis.
const BLUR_RADIUS: i32 = 2;
const BLUR_TAPS: u32 = 5u;
// The f32 exponent bits; all ones is inf or NaN.
const EXP_BITS: u32 = 0x7f800000u;

// A step's result: MISS ends the ray, HIT has a height, EMPTY is a covered cell with no surface
// (-inf in the pyramid: the ray goes on, the horizon does not rise).
const MISS: u32 = 0u;
const HIT: u32 = 1u;
const EMPTY: u32 = 2u;

struct Sample {
    state: u32,
    v: f32,
    dist: f32,
};

struct Level {
    offset: u32,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    full: vec4<i32>,
};

fn is_finite_bits(b: u32) -> bool {
    return (b & EXP_BITS) != EXP_BITS;
}

fn tab_f32(i: u32) -> f32 {
    return bitcast<f32>(tab[i]);
}

fn level_at(hdr: u32, l: u32) -> Level {
    let b = hdr + l * LEVEL_WORDS;
    return Level(
        tab[b],
        bitcast<i32>(tab[b + 1u]),
        bitcast<i32>(tab[b + 2u]),
        bitcast<i32>(tab[b + 3u]),
        bitcast<i32>(tab[b + 4u]),
        vec4<i32>(
            bitcast<i32>(tab[b + 5u]),
            bitcast<i32>(tab[b + 6u]),
            bitcast<i32>(tab[b + 7u]),
            bitcast<i32>(tab[b + 8u]),
        ),
    );
}

// floor(a / b) for b > 0 (i64::div_euclid of the CPU).
fn div_floor(a: i32, b: i32) -> i32 {
    let q = a / b;
    if (a - q * b < 0) {
        return q - 1;
    }
    return q;
}

fn miss() -> Sample {
    return Sample(MISS, 0.0, 0.0);
}

// A level value as a step result.
fn cell_sample(bits: u32, dist: f32) -> Sample {
    if (is_finite_bits(bits)) {
        return Sample(HIT, bitcast<f32>(bits), dist);
    }
    return Sample(EMPTY, 0.0, dist);
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    return a + (b - a) * t;
}

// terrane_light::horizon::cell_dist: distance from pixel (wx, wy) to the centre of cell
// (cx, cy) of size c base pixels, plus half a cell.
fn cell_dist(wx: i32, wy: i32, cx: i32, cy: i32, c: i32) -> f32 {
    let half = f32(c - 1) * 0.5;
    let dx = f32(cx * c - wx) + half;
    let dy = f32(cy * c - wy) + half;
    return sqrt(dx * dx + dy * dy) + half;
}

// True if cell (cx, cy) of a level lies fully inside the level's base field.
fn full_cell(lv: Level, cx: i32, cy: i32) -> bool {
    return cx >= lv.full.x && cx <= lv.full.y && cy >= lv.full.z && cy <= lv.full.w;
}

fn cell_index(lv: Level, cx: i32, cy: i32) -> u32 {
    return lv.offset + u32((cy - lv.y0) * lv.w + (cx - lv.x0));
}

// Bilinear fine height at offset (ox, oy) from pixel (wx, wy); MISS outside the field or where
// a corner has no surface.
fn fine_bilinear(wx: i32, wy: i32, ox: f32, oy: f32, dist: f32) -> Sample {
    let lv = level_at(u.off_fine_hdr, 0u);
    let fx = floor(ox);
    let fy = floor(oy);
    let lx = wx + i32(fx) - lv.x0;
    let ly = wy + i32(fy) - lv.y0;
    if (!(lx >= 0 && ly >= 0 && lx + 1 < lv.w && ly + 1 < lv.h)) {
        return miss();
    }
    let i = lv.offset + u32(ly * lv.w + lx);
    let w = u32(lv.w);
    let a = fine[i];
    let b = fine[i + 1u];
    let c = fine[i + w];
    let d = fine[i + w + 1u];
    if (!(is_finite_bits(a) && is_finite_bits(b) && is_finite_bits(c) && is_finite_bits(d))) {
        return miss();
    }
    let tx = ox - fx;
    let ty = oy - fy;
    let v = lerp(
        lerp(bitcast<f32>(a), bitcast<f32>(b), tx),
        lerp(bitcast<f32>(c), bitcast<f32>(d), tx),
        ty,
    );
    return Sample(HIT, v, dist);
}

// The fine max-pyramid cell of `level` that holds pixel (sx, sy), if fully covered.
fn fine_pyramid(wx: i32, wy: i32, sx: i32, sy: i32, level: u32) -> Sample {
    if (level >= u.n_fine) {
        return miss();
    }
    let lv = level_at(u.off_fine_hdr, level);
    let cx = sx >> level;
    let cy = sy >> level;
    if (!full_cell(lv, cx, cy)) {
        return miss();
    }
    return cell_sample(fine[cell_index(lv, cx, cy)], cell_dist(wx, wy, cx, cy, 1 << level));
}

// The coarse max-pyramid cell of level m that holds fine pixel (sx, sy).
fn coarse_pyramid(wx: i32, wy: i32, sx: i32, sy: i32, m: u32) -> Sample {
    if (m >= u.n_coarse) {
        return miss();
    }
    let f = u.coarse_factor;
    let lv = level_at(u.off_coarse_hdr, m);
    let cx = div_floor(sx, f) >> m;
    let cy = div_floor(sy, f) >> m;
    if (!full_cell(lv, cx, cy)) {
        return miss();
    }
    return cell_sample(coarse[cell_index(lv, cx, cy)], cell_dist(wx, wy, cx, cy, f << m));
}

// Coarse pixel coordinate and fraction along one axis of the fine point `w + 0.5 + o` (fine
// pixel units): `(w + 0.5 + o) / f - 0.5 - c0` of the CPU (f64 there), in integers plus a
// fraction below one so no large f32 appears: with o = io + r (io = floor(o)),
// 2 f x = N + 2 r with N = 2 (w - c0 f + io) + 1 - f.
fn coarse_axis(w: i32, o: f32, c0: i32, f: i32) -> vec2<f32> {
    let io = floor(o);
    let r = o - io;
    let n = 2 * (w - c0 * f + i32(io)) + 1 - f;
    let two_f = 2 * f;
    var k = div_floor(n, two_f);
    var t = (f32(n - k * two_f) + 2.0 * r) / f32(two_f);
    if (t >= 1.0) {
        k = k + 1;
        t = t - 1.0;
    }
    return vec2<f32>(f32(k), t);
}

// Bilinear coarse height at offset (ox, oy) from fine pixel (wx, wy).
fn coarse_bilinear(wx: i32, wy: i32, ox: f32, oy: f32, dist: f32) -> Sample {
    let lv = level_at(u.off_coarse_hdr, 0u);
    let ax = coarse_axis(wx, ox, lv.x0, u.coarse_factor);
    let ay = coarse_axis(wy, oy, lv.y0, u.coarse_factor);
    let x0 = i32(ax.x);
    let y0 = i32(ay.x);
    if (x0 < 0 || y0 < 0 || x0 + 1 >= lv.w || y0 + 1 >= lv.h) {
        return miss();
    }
    let i = lv.offset + u32(y0 * lv.w + x0);
    let w = u32(lv.w);
    let a = coarse[i];
    let b = coarse[i + 1u];
    let c = coarse[i + w];
    let d = coarse[i + w + 1u];
    if (!(is_finite_bits(a) && is_finite_bits(b) && is_finite_bits(c) && is_finite_bits(d))) {
        return miss();
    }
    let v = lerp(
        lerp(bitcast<f32>(a), bitcast<f32>(b), ax.y),
        lerp(bitcast<f32>(c), bitcast<f32>(d), ax.y),
        ay.y,
    );
    return Sample(HIT, v, dist);
}

// Height and slope distance of step k in direction `dir` from pixel (wx, wy): the fine field
// inside the fine radius, else (or where it has no full cell) the coarse field.
fn step_sample(wx: i32, wy: i32, k: u32, dir: vec2<f32>) -> Sample {
    let dist = tab_f32(u.off_steps + 2u * k);
    let level = tab[u.off_steps + 2u * k + 1u];
    let ox = dist * dir.x;
    let oy = dist * dir.y;
    let sx = wx + i32(floor(0.5 + ox));
    let sy = wy + i32(floor(0.5 + oy));
    if (dist <= u.fine_radius) {
        var s: Sample;
        if (level == 0u) {
            s = fine_bilinear(wx, wy, ox, oy, dist);
        } else {
            s = fine_pyramid(wx, wy, sx, sy, level);
        }
        if (s.state != MISS) {
            return s;
        }
    }
    if (u.coarse_factor == 0) {
        return miss();
    }
    let m = bitcast<i32>(tab[u.off_coarse_level + level]);
    if (m >= 0) {
        return coarse_pyramid(wx, wy, sx, sy, u32(m));
    }
    return coarse_bilinear(wx, wy, ox, oy, dist);
}

// The largest slope over steps k0..k1 (0 for a horizon below the horizontal); the first MISS
// ends the ray.
fn march(wx: i32, wy: i32, h0: f32, dir: vec2<f32>, k0: u32, k1: u32) -> f32 {
    var smax: f32 = 0.0;
    for (var k = k0; k < k1; k = k + 1u) {
        let s = step_sample(wx, wy, k, dir);
        if (s.state == MISS) {
            break;
        }
        if (s.state == HIT) {
            let sl = (s.v - h0) / (s.dist * u.px_m);
            if (sl > smax) {
                smax = sl;
            }
        }
    }
    return smax;
}

// Raw sample index and world pixel of an invocation of the raw band grid.
struct RawPoint {
    index: u32,
    gx: i32,
    gy: i32,
    wx: i32,
    wy: i32,
};

fn raw_point(p: vec2<u32>) -> RawPoint {
    let gx = u.band_gx0 + i32(p.x);
    let gy = u.band_gy0 + i32(p.y);
    return RawPoint(p.y * u.raw_w + p.x, gx, gy, gx * u.stride, gy * u.stride);
}

// Index into the 16 interleaved rotations (terrane_light::horizon::ROTATION_4X4 order).
fn rotation(gx: i32, gy: i32) -> u32 {
    return u32((gy & 3) * 4 + (gx & 3));
}

fn direction(off: u32, rot: u32, n: u32, i: u32) -> vec2<f32> {
    let b = off + 2u * (rot * n + i);
    return vec2<f32>(tab_f32(b), tab_f32(b + 1u));
}

// The fine height at world pixel (wx, wy) as bits, if inside the field.
fn fine_height_bits(wx: i32, wy: i32) -> vec2<u32> {
    let lv = level_at(u.off_fine_hdr, 0u);
    let x = wx - lv.x0;
    let y = wy - lv.y0;
    if (x < 0 || y < 0 || x >= lv.w || y >= lv.h) {
        return vec2<u32>(0u, 0u);
    }
    let b = fine[lv.offset + u32(y * lv.w + x)];
    return vec2<u32>(select(0u, 1u, is_finite_bits(b)), b);
}

@compute @workgroup_size(8, 8, 1)
fn far_scan(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let q = raw_point(terrane_pixel(gid));
    let h = fine_height_bits(q.wx, q.wy);
    if (h.x == 0u) {
        // no height: open sky (the CPU's write_open_sky)
        if (u.dir == 0u) {
            raw[q.index * RAW_CH] = 1.0;
            raw[q.index * RAW_CH + 1u] = 0.0;
            raw[q.index * RAW_CH + 2u] = 0.0;
        }
        far[q.index * FAR_DIRS + u.dir] = 0.0;
        return;
    }
    let h0 = bitcast<f32>(h.y);
    if (u.dir == 0u) {
        raw[q.index * RAW_CH + 1u] = 1.0;
        raw[q.index * RAW_CH + 2u] = h0;
    }
    let d = direction(u.off_far, rotation(q.gx, q.gy), FAR_DIRS, u.dir);
    far[q.index * FAR_DIRS + u.dir] = march(q.wx, q.wy, h0, d, u.far_start, u.far_end);
}

@compute @workgroup_size(8, 8, 1)
fn near_scan(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let q = raw_point(terrane_pixel(gid));
    if (raw[q.index * RAW_CH + 1u] == 0.0) {
        return;
    }
    let h0 = raw[q.index * RAW_CH + 2u];
    let rot = rotation(q.gx, q.gy);
    let d = direction(u.off_near, rot, u.near_n, u.dir);
    let near = march(q.wx, q.wy, h0, d, 0u, u.near_end);
    let j = tab[u.off_n2f + rot * u.near_n + u.dir];
    let s = max(near, far[q.index * FAR_DIRS + j]);
    var acc = 1.0 / (1.0 + s * s);
    if (u.dir > 0u) {
        acc = raw[q.index * RAW_CH] + acc;
    }
    if (u.dir + 1u == u.near_n) {
        acc = acc / f32(u.near_n);
    }
    raw[q.index * RAW_CH] = acc;
}

@compute @workgroup_size(8, 8, 1)
fn blur_band(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let bw = u.raw_w - 4u;
    let o = (p.y * bw + p.x) * RAW_CH;
    let c = ((p.y + 2u) * u.raw_w + p.x + 2u) * RAW_CH;
    blurred[o + 1u] = raw[c + 1u];
    blurred[o + 2u] = raw[c + 2u];
    if (raw[c + 1u] == 0.0) {
        blurred[o] = raw[c];
        return;
    }
    let hc = raw[c + 2u];
    var acc: f32 = 0.0;
    var wsum: f32 = 0.0;
    for (var j = 0u; j < BLUR_TAPS; j = j + 1u) {
        for (var i = 0u; i < BLUR_TAPS; i = i + 1u) {
            let n = ((p.y + j) * u.raw_w + p.x + i) * RAW_CH;
            if (raw[n + 1u] == 0.0) {
                continue;
            }
            let dh = (raw[n + 2u] - hc) / u.sigma;
            let w = tab_f32(u.off_taps + i) * tab_f32(u.off_taps + j) / (1.0 + dh * dh);
            wsum = wsum + w;
            acc = acc + w * raw[n];
        }
    }
    blurred[o] = acc / wsum;
}

@compute @workgroup_size(8, 8, 1)
fn upsample(@builtin(global_invocation_id) gid: vec3<u32>) {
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
    // blurred band origin: the raw band grown by the blur radius
    let bx = gx0 - (u.band_gx0 + BLUR_RADIUS);
    let by = gy0 - (u.band_gy0 + BLUR_RADIUS);
    let bw = i32(u.raw_w) - 2 * BLUR_RADIUS;
    var acc: f32 = 0.0;
    var wsum: f32 = 0.0;
    for (var j = 0; j < 2; j = j + 1) {
        let wyb = select(ty, 1.0 - ty, j == 0);
        for (var i = 0; i < 2; i = i + 1) {
            let wxb = select(tx, 1.0 - tx, i == 0);
            let wb = wxb * wyb;
            if (wb == 0.0) {
                continue;
            }
            let n = u32((by + j) * bw + bx + i) * RAW_CH;
            if (blurred[n + 1u] == 0.0) {
                continue;
            }
            let dh = (blurred[n + 2u] - ph) / u.sigma;
            let w = wb / (1.0 + dh * dh);
            wsum = wsum + w;
            acc = acc + w * blurred[n];
        }
    }
    var ao: f32 = 1.0;
    if (wsum > 0.0) {
        ao = acc / wsum;
    }
    out_ao[(u.out_row0 + p.y) * u.out_w + p.x] = clamp(ao, 0.0, 1.0);
}
