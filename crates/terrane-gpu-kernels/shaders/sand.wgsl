// Terrane GPU kernel of the tile phase of `aeolian.wind_sand` (owner GP7). Joined after the
// shared COMMON and after `snow.wgsl`, whose bindings, B-spline copy (`upsample`) and layered
// relaxation (`relax`, rule Talus at the slip angle) it uses.
//
// `finish` runs once on the core region (size `sw x sh` at `ox, oy` in the window) after the
// avalanche steps, like the CPU's per-pixel loop (pack aeolian `sand.rs`):
//
//   - the slip face mask from the central-difference gradient of the surface `bed + sand` in
//     the window (edges clamped), its downwind facing and the sand depth;
//   - the ripples: crests across the wind with wavy crest lines from two value noises; the
//     noise lattice values (`hash_unit` of the world cells) and the per-column and per-row
//     terms come from the host, so no world coordinate is a float here (gpu contract B4.2:
//     integer world cells for anything hashed). The phase uses `sin` (a wider tolerance is
//     written in the kernel spec).
//
// Writes the sand depth (`next`, core size) and the slip face mask (`slip`, core size).
//
// Constants (`k`): [0] 1 / (2 px), [1] [2] wind (x, y), [3] slip tan, [4] ripple fade,
// [5] ripple height (0: no ripples), [6] width of lattice A, [7] start of lattice B in `lat`,
// [8] width of lattice B.
// Column table (`tx`) and row table (`ty`), five values per column or row: the along-wind term
// (the fraction of `x * wind.x / spacing`, or of `y * wind.y / spacing`), then for noise A and B
// the lattice index (relative, a whole number) and the fraction.

@group(0) @binding(8) var<storage, read> lat: array<f32>;
@group(0) @binding(9) var<storage, read_write> slip: array<f32>;

// Sand this deep (m) counts fully for the slip face mask (the CPU's SLIP_SAND_DEPTH_M).
const SLIP_SAND_DEPTH_M: f32 = 0.5;
// Slip face bands of slope (share of the slip slope) and facing (cosine).
const SLIP_SLOPE_LO: f32 = 0.7;
const SLIP_SLOPE_HI: f32 = 0.95;
const SLIP_FACING_LO: f32 = 0.3;
const SLIP_FACING_HI: f32 = 0.7;
// Ripples show fully on sand at least this many ripple heights deep.
const RIPPLE_FULL_DEPTH: f32 = 4.0;
// Weights of the two crest wobble noises in wavelengths, and of the second harmonic.
const WOBBLE_A: f32 = 1.2;
const WOBBLE_B: f32 = 0.8;
const SECOND_HARMONIC: f32 = 0.3;
const TAU: f32 = 6.28318530717958647692;

fn saturate(x: f32) -> f32 {
    return clamp(x, 0.0, 1.0);
}

// Hermite smoothstep between e0 and e1 (the CPU's `fmath::smoothstep`).
fn smooth_step(e0: f32, e1: f32, x: f32) -> f32 {
    let t = saturate((x - e0) / (e1 - e0));
    return t * t * (3.0 - 2.0 * t);
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    return a + (b - a) * t;
}

// Surface of window pixel (x, y), edges clamped at the far side.
fn surf(x: u32, y: u32) -> f32 {
    let i = min(y, u.h - 1u) * u.w + min(x, u.w - 1u);
    return bed[i] + cur[i];
}

// Value noise from the lattice block starting at `base` of width `lw`: cell (ix, iy), fractions
// (fx, fy).
fn value_noise(base: u32, lw: u32, ix: u32, iy: u32, fx: f32, fy: f32) -> f32 {
    let i = base + iy * lw + ix;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let a = lerp(lat[i], lat[i + 1u], sx);
    let b = lerp(lat[i + lw], lat[i + lw + 1u], sx);
    return lerp(a, b, sy);
}

// Ripple offset (m) at core pixel (x, y) (the CPU's `ripple`).
fn ripple(x: u32, y: u32) -> f32 {
    let c = 5u * x;
    let r = 5u * y;
    let va = value_noise(0u, u32(k[6]), u32(tx[c + 1u]), u32(ty[r + 1u]), tx[c + 2u], ty[r + 2u]);
    let vb = value_noise(u32(k[7]), u32(k[8]), u32(tx[c + 3u]), u32(ty[r + 3u]), tx[c + 4u], ty[r + 4u]);
    let wobble = va * WOBBLE_A + vb * WOBBLE_B;
    let phase = fract(tx[c] + ty[r] + wobble);
    let t = phase * TAU;
    let v = sin(t) + SECOND_HARMONIC * sin(2.0 * t);
    return 0.5 * k[5] * v;
}

@compute @workgroup_size(8, 8, 1)
fn finish(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let wx = u.ox + p.x;
    let wy = u.oy + p.y;
    let i = wy * u.w + wx;
    let inv = k[0];
    let gx = (surf(wx + 1u, wy) - surf(max(wx, 1u) - 1u, wy)) * inv;
    let gy = (surf(wx, wy + 1u) - surf(wx, max(wy, 1u) - 1u)) * inv;
    let g = sqrt(gx * gx + gy * gy);
    var facing = 0.0;
    if (g > 0.0) {
        facing = -(gx * k[1] + gy * k[2]) / g;
    }
    let sand = cur[i];
    let on_sand = saturate(sand / SLIP_SAND_DEPTH_M);
    let sf = smooth_step(SLIP_SLOPE_LO * k[3], SLIP_SLOPE_HI * k[3], g)
        * smooth_step(SLIP_FACING_LO, SLIP_FACING_HI, facing) * on_sand;
    var d = sand;
    if (k[4] > 0.0 && k[5] > 0.0) {
        let kk = k[4] * (1.0 - sf) * saturate(d / (RIPPLE_FULL_DEPTH * k[5]));
        d = max(d + kk * ripple(p.x, p.y), 0.0);
    }
    let o = p.y * u.sw + p.x;
    next[o] = d;
    slip[o] = sf;
}
