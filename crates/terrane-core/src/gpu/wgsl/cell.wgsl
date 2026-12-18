// Terrane shared WGSL: world-cell arithmetic on two u32 words (owner GP0).
// A cell is an i64 in two's complement as vec2<u32>(low, high). WGSL has no 64-bit integer.
// Every function equals the wrapping i64 operation; checked by the tests of `gpu::wgsl`.

// An i32 as a cell (sign extension).
fn cell_from_i32(v: i32) -> vec2<u32> {
    return vec2<u32>(bitcast<u32>(v), select(0u, 0xffffffffu, v < 0));
}

// A u32 as a cell.
fn cell_from_u32(v: u32) -> vec2<u32> {
    return vec2<u32>(v, 0u);
}

// a + b (wrapping).
fn cell_add(a: vec2<u32>, b: vec2<u32>) -> vec2<u32> {
    let lo = a.x + b.x;
    let carry = select(0u, 1u, lo < a.x);
    return vec2<u32>(lo, a.y + b.y + carry);
}

// a + d for a small signed offset (pixel steps).
fn cell_add_i32(a: vec2<u32>, d: i32) -> vec2<u32> {
    return cell_add(a, cell_from_i32(d));
}

// a - b (wrapping).
fn cell_sub(a: vec2<u32>, b: vec2<u32>) -> vec2<u32> {
    let lo = a.x - b.x;
    let borrow = select(0u, 1u, a.x < b.x);
    return vec2<u32>(lo, a.y - b.y - borrow);
}

// -a (wrapping).
fn cell_neg(a: vec2<u32>) -> vec2<u32> {
    return cell_sub(vec2<u32>(0u, 0u), a);
}

// a == b.
fn cell_eq(a: vec2<u32>, b: vec2<u32>) -> bool {
    return a.x == b.x && a.y == b.y;
}

// a < b, signed.
fn cell_lt(a: vec2<u32>, b: vec2<u32>) -> bool {
    if (a.y != b.y) {
        return bitcast<i32>(a.y) < bitcast<i32>(b.y);
    }
    return a.x < b.x;
}

// Arithmetic shift right by k in 0..63: floor(a / 2^k), the cell of a coarser lattice.
fn cell_shr(a: vec2<u32>, k: u32) -> vec2<u32> {
    let sign = select(0u, 0xffffffffu, bitcast<i32>(a.y) < 0);
    if (k == 0u) {
        return a;
    }
    if (k < 32u) {
        let lo = (a.x >> k) | (a.y << (32u - k));
        let hi = bitcast<u32>(bitcast<i32>(a.y) >> k);
        return vec2<u32>(lo, hi);
    }
    if (k == 32u) {
        return vec2<u32>(a.y, sign);
    }
    return vec2<u32>(bitcast<u32>(bitcast<i32>(a.y) >> (k - 32u)), sign);
}

// Shift left by k in 0..63 (wrapping): a * 2^k.
fn cell_shl(a: vec2<u32>, k: u32) -> vec2<u32> {
    if (k == 0u) {
        return a;
    }
    if (k < 32u) {
        return vec2<u32>(a.x << k, (a.y << k) | (a.x >> (32u - k)));
    }
    if (k == 32u) {
        return vec2<u32>(0u, a.x);
    }
    return vec2<u32>(0u, a.x << (k - 32u));
}

// The low k bits (k in 0..32) as a u32: a mod 2^k, always in 0 .. 2^k - 1 (Euclidean).
fn cell_low_bits(a: vec2<u32>, k: u32) -> u32 {
    if (k >= 32u) {
        return a.x;
    }
    return a.x & ((1u << k) - 1u);
}

// The full 64-bit product of two u32 as vec2<u32>(low, high), in 16-bit limbs.
fn cell_mul_wide(a: u32, b: u32) -> vec2<u32> {
    let a0 = a & 0xffffu;
    let a1 = a >> 16u;
    let b0 = b & 0xffffu;
    let b1 = b >> 16u;
    let p00 = a0 * b0;
    let p01 = a0 * b1;
    let p10 = a1 * b0;
    let p11 = a1 * b1;
    let mid = (p00 >> 16u) + (p01 & 0xffffu) + (p10 & 0xffffu);
    let lo = (p00 & 0xffffu) | (mid << 16u);
    let hi = p11 + (p01 >> 16u) + (p10 >> 16u) + (mid >> 16u);
    return vec2<u32>(lo, hi);
}

// a * m (wrapping) for an unsigned factor.
fn cell_mul_u32(a: vec2<u32>, m: u32) -> vec2<u32> {
    let w = cell_mul_wide(a.x, m);
    return vec2<u32>(w.x, w.y + a.y * m);
}

// The difference a - b as an f32. Exact while |a - b| < 2^24; for offsets inside a tile.
fn cell_offset_f32(a: vec2<u32>, b: vec2<u32>) -> f32 {
    let d = cell_sub(a, b);
    return f32(bitcast<i32>(d.x));
}
