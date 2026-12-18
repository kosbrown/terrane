//! Small deterministic random source (SplitMix64). Private helper. Owner: E8.

/// SplitMix64: fixed sequence for a given seed on every platform.
#[derive(Clone, Debug)]
pub(crate) struct SplitMix64(u64);

impl SplitMix64 {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    pub(crate) fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    /// Uniform in [-1, 1).
    pub(crate) fn signed(&mut self) -> f64 {
        self.next_f64() * 2.0 - 1.0
    }
}

/// Hash of three small integers into one seed.
pub(crate) fn hash3(a: u64, b: u64, c: u64) -> u64 {
    let mut r = SplitMix64::new(a.wrapping_mul(0x1000_0000_01B3) ^ 0xC0DE_7E44_A1E0_0001);
    let x = r.next_u64() ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut r = SplitMix64::new(x);
    let y = r.next_u64() ^ c.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    SplitMix64::new(y).next_u64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_in_range() {
        let mut a = SplitMix64::new(7);
        let mut b = SplitMix64::new(7);
        for _ in 0..1000 {
            let x = a.next_f64();
            assert_eq!(x.to_bits(), b.next_f64().to_bits());
            assert!((0.0..1.0).contains(&x));
        }
        assert_ne!(hash3(1, 2, 3), hash3(1, 3, 2));
        assert_eq!(hash3(4, 5, 6), hash3(4, 5, 6));
    }
}
