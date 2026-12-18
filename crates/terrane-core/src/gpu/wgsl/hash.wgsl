// Terrane shared WGSL: the world-cell hash, a word-for-word copy of `ops::hash` (owner GP0).
// 32-bit word operations only. 64-bit values arrive as vec2<u32>(low, high).
// Checked against `ops::hash::TEST_VECTORS` by the tests of `gpu::wgsl`.

const TERRANE_HASH_INIT: u32 = 0x9e3779b9u;

fn terrane_rotl(x: u32, r: u32) -> u32 {
    return (x << r) | (x >> (32u - r));
}

// One MurmurHash3 round: mixes word k into state h.
fn terrane_mix(h: u32, k: u32) -> u32 {
    var k1: u32 = k * 0xcc9e2d51u;
    k1 = terrane_rotl(k1, 15u);
    k1 = k1 * 0x1b873593u;
    var h1: u32 = h ^ k1;
    h1 = terrane_rotl(h1, 13u);
    return h1 * 5u + 0xe6546b64u;
}

// MurmurHash3 finaliser.
fn terrane_fmix(h0: u32) -> u32 {
    var h: u32 = h0;
    h = h ^ (h >> 16u);
    h = h * 0x85ebca6bu;
    h = h ^ (h >> 13u);
    h = h * 0xc2b2ae35u;
    return h ^ (h >> 16u);
}

// The hash on split words (same order as `ops::hash::hash_words`).
fn terrane_hash_words(s0: u32, s1: u32, salt: u32, x0: u32, x1: u32, y0: u32, y1: u32, round: u32) -> u32 {
    var h: u32 = TERRANE_HASH_INIT;
    h = terrane_mix(h, s0);
    h = terrane_mix(h, s1);
    h = terrane_mix(h, salt);
    h = terrane_mix(h, x0);
    h = terrane_mix(h, x1);
    h = terrane_mix(h, y0);
    h = terrane_mix(h, y1);
    h = terrane_mix(h, round);
    return terrane_fmix(h ^ 32u);
}

// The hash of a world cell: seed and cells as vec2<u32>(low, high).
fn terrane_hash(seed: vec2<u32>, salt: u32, ix: vec2<u32>, iy: vec2<u32>, round: u32) -> u32 {
    return terrane_hash_words(seed.x, seed.y, salt, ix.x, ix.y, iy.x, iy.y, round);
}

// Hash of a single word (sub-seeds).
fn terrane_hash_word(x: u32) -> u32 {
    return terrane_fmix(terrane_mix(TERRANE_HASH_INIT, x) ^ 4u);
}

// The top 24 bits as an f32 in [0, 1) (exact).
fn terrane_to_unit(h: u32) -> f32 {
    return f32(h >> 8u) * (1.0 / 16777216.0);
}

// The hash as an f32 in [-1, 1).
fn terrane_to_signed(h: u32) -> f32 {
    return terrane_to_unit(h) * 2.0 - 1.0;
}
