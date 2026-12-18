//! ops::hash: the one source of randomness (plan 2.3, 2.9, 2.10).
//!
//! Owner: E0b.
//!
//! `hash(seed, salt, ix, iy, round)` is keyed by world cell. It is defined in **32-bit word
//! operations only** (wrapping 32-bit multiply, xor, shift, rotate; no 64-bit multiply), so a WGSL
//! copy gives the same integers. The 64-bit inputs are split into two u32 words, low word first
//! (two's complement for the i64 cells): this is the only 64-bit operation and it is a plain
//! bit split, which WGSL receives as two `u32` values.
//!
//! The mixing is the MurmurHash3 x86_32 round and finaliser over the eight words
//! `seed_lo, seed_hi, salt, ix_lo, ix_hi, iy_lo, iy_hi, round`, starting from `0x9E3779B9`,
//! with length 32 xored in before the finaliser. [`TEST_VECTORS`] is the shared table that the
//! WGSL text in `gpu::wgsl` (GP0) is checked against.

/// Start value of the hash state.
pub const HASH_INIT: u32 = 0x9E37_79B9;

/// One MurmurHash3 round: mixes word `k` into state `h`.
#[inline]
pub const fn mix(h: u32, k: u32) -> u32 {
    let k = k
        .wrapping_mul(0xcc9e_2d51)
        .rotate_left(15)
        .wrapping_mul(0x1b87_3593);
    (h ^ k)
        .rotate_left(13)
        .wrapping_mul(5)
        .wrapping_add(0xe654_6b64)
}

/// MurmurHash3 finaliser.
#[inline]
pub const fn fmix(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

/// An i64 cell as `[low, high]` u32 words (two's complement), the form WGSL receives.
#[inline]
pub const fn cell_words(c: i64) -> [u32; 2] {
    [c as u32, (c >> 32) as u32]
}

/// A u64 as `[low, high]` u32 words.
#[inline]
pub const fn u64_words(v: u64) -> [u32; 2] {
    [v as u32, (v >> 32) as u32]
}

/// The hash of a world cell. `salt` separates uses inside one node, `round` iterations.
#[inline]
pub const fn hash(seed: u64, salt: u32, ix: i64, iy: i64, round: u32) -> u32 {
    let [s0, s1] = u64_words(seed);
    let [x0, x1] = cell_words(ix);
    let [y0, y1] = cell_words(iy);
    hash_words(s0, s1, salt, x0, x1, y0, y1, round)
}

/// [`hash`] on already split words (the exact form of the WGSL function).
#[inline]
#[allow(clippy::too_many_arguments)]
pub const fn hash_words(
    s0: u32,
    s1: u32,
    salt: u32,
    x0: u32,
    x1: u32,
    y0: u32,
    y1: u32,
    round: u32,
) -> u32 {
    let mut h = HASH_INIT;
    h = mix(h, s0);
    h = mix(h, s1);
    h = mix(h, salt);
    h = mix(h, x0);
    h = mix(h, x1);
    h = mix(h, y0);
    h = mix(h, y1);
    h = mix(h, round);
    fmix(h ^ 32)
}

/// Hash of a single word (for deriving sub-seeds).
#[inline]
pub const fn hash_word(x: u32) -> u32 {
    fmix(mix(HASH_INIT, x) ^ 4)
}

/// Mix two 64-bit seeds into one (word operations only), for example world seed and node seed.
#[inline]
pub const fn combine_seeds(a: u64, b: u64) -> u64 {
    let [a0, a1] = u64_words(a);
    let [b0, b1] = u64_words(b);
    let lo = fmix(mix(mix(mix(mix(HASH_INIT, a0), a1), b0), b1) ^ 16);
    let hi = fmix(mix(mix(mix(mix(lo, b1), b0), a1), a0) ^ 16);
    (hi as u64) << 32 | lo as u64
}

/// The top 24 bits of `h` as an f32 in `[0, 1)` (exact: every value is a multiple of 2^-24).
#[inline]
pub fn to_unit(h: u32) -> f32 {
    (h >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// `h` as an f32 in `[-1, 1)`.
#[inline]
pub fn to_signed(h: u32) -> f32 {
    to_unit(h) * 2.0 - 1.0
}

/// `to_unit(hash(..))`.
#[inline]
pub fn hash_unit(seed: u64, salt: u32, ix: i64, iy: i64, round: u32) -> f32 {
    to_unit(hash(seed, salt, ix, iy, round))
}

/// A deterministic stream for one world-aligned block (plan 2.9: streams are seeded per block,
/// never per thread or band). Value `n` is `hash(seed, salt, bx, by, n)`.
#[derive(Clone, Debug)]
pub struct BlockRng {
    pub seed: u64,
    pub salt: u32,
    pub bx: i64,
    pub by: i64,
    pub counter: u32,
}

impl BlockRng {
    pub fn new(seed: u64, salt: u32, bx: i64, by: i64) -> Self {
        Self {
            seed,
            salt,
            bx,
            by,
            counter: 0,
        }
    }

    /// Next u32 of the stream.
    pub fn next_u32(&mut self) -> u32 {
        let h = hash(self.seed, self.salt, self.bx, self.by, self.counter);
        self.counter = self.counter.wrapping_add(1);
        h
    }

    /// Next value in `[0, 1)`.
    pub fn next_unit(&mut self) -> f32 {
        to_unit(self.next_u32())
    }
}

/// One entry of the shared test-vector table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HashVector {
    pub seed: u64,
    pub salt: u32,
    pub ix: i64,
    pub iy: i64,
    pub round: u32,
    pub expected: u32,
}

/// Test vectors (computed by an independent implementation): cells below and above 2^32,
/// negative cells, the 256K far corner and extreme i64 values. The WGSL copy must reproduce them.
pub const TEST_VECTORS: &[HashVector] = &[
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: 0,
        iy: 0,
        round: 0,
        expected: 0xdedc1d09,
    },
    HashVector {
        seed: 0x1,
        salt: 0x0,
        ix: 0,
        iy: 0,
        round: 0,
        expected: 0x83e7e4c4,
    },
    HashVector {
        seed: 0x0,
        salt: 0x1,
        ix: 0,
        iy: 0,
        round: 0,
        expected: 0xec2ba76e,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: 1,
        iy: 0,
        round: 0,
        expected: 0xb69d76f1,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: 0,
        iy: 1,
        round: 0,
        expected: 0x9cc07d5c,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: 0,
        iy: 0,
        round: 1,
        expected: 0x39dac7d0,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: -1,
        iy: 0,
        round: 0,
        expected: 0x8347bf11,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: 0,
        iy: -1,
        round: 0,
        expected: 0x4b81f6a3,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: -1,
        iy: -1,
        round: 0,
        expected: 0x821b0a04,
    },
    HashVector {
        seed: 0x2a,
        salt: 0x7,
        ix: -5,
        iy: 3,
        round: 2,
        expected: 0x88e52023,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: 4294967295,
        iy: 0,
        round: 0,
        expected: 0x1fdcae44,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: 4294967296,
        iy: 0,
        round: 0,
        expected: 0x396af285,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: 4294967297,
        iy: 0,
        round: 0,
        expected: 0xf88679d0,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: 0,
        iy: 5000000000,
        round: 0,
        expected: 0x9319c46e,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: -4294967296,
        iy: 0,
        round: 0,
        expected: 0x2f574661,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: -4294967297,
        iy: -1099511627776,
        round: 0,
        expected: 0xc84f15d3,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: 262143,
        iy: 262143,
        round: 0,
        expected: 0xe33e9d7c,
    },
    HashVector {
        seed: 0x0,
        salt: 0x0,
        ix: -262144,
        iy: 262143,
        round: 0,
        expected: 0xd9ee3e12,
    },
    HashVector {
        seed: 0xdeadbeefcafebabe,
        salt: 0xffffffff,
        ix: 9223372036854775807,
        iy: -9223372036854775808,
        round: 4294967295,
        expected: 0x599eb2cd,
    },
    HashVector {
        seed: 0xffffffffffffffff,
        salt: 0x3,
        ix: 123456789012,
        iy: -987654321098,
        round: 9,
        expected: 0x6896f2f9,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_match() {
        for v in TEST_VECTORS {
            assert_eq!(
                hash(v.seed, v.salt, v.ix, v.iy, v.round),
                v.expected,
                "{v:?}"
            );
        }
    }

    #[test]
    fn vectors_cover_required_ranges() {
        let big = 1i64 << 32;
        assert!(
            TEST_VECTORS
                .iter()
                .any(|v| v.ix.abs() < big && v.iy.abs() < big && v.ix >= 0)
        );
        assert!(TEST_VECTORS.iter().any(|v| v.ix >= big || v.iy >= big));
        assert!(TEST_VECTORS.iter().any(|v| v.ix < 0 || v.iy < 0));
        assert!(TEST_VECTORS.iter().any(|v| v.ix <= -big || v.iy <= -big));
    }

    #[test]
    fn words_split() {
        assert_eq!(cell_words(-1), [u32::MAX, u32::MAX]);
        assert_eq!(cell_words(1 << 32), [0, 1]);
        assert_eq!(cell_words(-(1 << 32)), [0, u32::MAX]);
        assert_eq!(u64_words(0x1234_5678_9abc_def0), [0x9abc_def0, 0x1234_5678]);
        let [a, b] = cell_words(-5);
        assert_eq!(hash_words(0, 0, 0, a, b, 0, 0, 0), hash(0, 0, -5, 0, 0));
    }

    #[test]
    fn unit_ranges_and_spread() {
        assert_eq!(to_unit(0), 0.0);
        assert!(to_unit(u32::MAX) < 1.0);
        assert_eq!(to_signed(0), -1.0);
        let mut sum = 0.0f64;
        let n = 100_000;
        for i in 0..n {
            let u = hash_unit(7, 1, i, -i, 0);
            assert!((0.0..1.0).contains(&u));
            sum += u as f64;
        }
        let mean = sum / n as f64;
        assert!((mean - 0.5).abs() < 0.01, "{mean}");
    }

    #[test]
    fn neighbours_differ_and_avalanche() {
        // Flipping one input bit changes about half the output bits on average.
        let mut total = 0u32;
        let n = 2000;
        for i in 0..n {
            let a = hash(1, 2, i, 3, 4);
            let b = hash(1, 2, i ^ 1, 3, 4);
            total += (a ^ b).count_ones();
        }
        let avg = total as f64 / n as f64;
        assert!((avg - 16.0).abs() < 1.0, "{avg}");
        assert_ne!(hash_word(1), hash_word(2));
    }

    #[test]
    fn combine_and_stream() {
        assert_ne!(combine_seeds(1, 2), combine_seeds(2, 1));
        assert_eq!(combine_seeds(5, 6), combine_seeds(5, 6));
        let mut r = BlockRng::new(9, 1, -3, 4);
        let a = r.next_u32();
        let b = r.next_unit();
        assert_eq!(a, hash(9, 1, -3, 4, 0));
        assert_eq!(b, to_unit(hash(9, 1, -3, 4, 1)));
        assert_eq!(r.counter, 2);
    }
}
