//! The random numbers of the model (storm tracks only): mulberry32, seeded exactly like the
//! Tempestarium test hook `SIM.seed`, so a seed gives the same series as the JavaScript model.

/// A mulberry32 stream.
#[derive(Clone, Debug)]
pub(crate) struct Mulberry32 {
    state: u32,
}

impl Mulberry32 {
    /// `st = (n * 2654435761) >>> 0`, with the product rounded to f64 like JavaScript does.
    pub(crate) fn new(seed: u32) -> Self {
        let product = f64::from(seed) * 2654435761.0;
        Self {
            state: (product % 4294967296.0) as u32,
        }
    }

    /// The next number in 0..1.
    pub(crate) fn next_unit(&mut self) -> f64 {
        self.state = self.state.wrapping_add(0x6D2B_79F5);
        let mut v = self.state;
        v = (v ^ (v >> 15)).wrapping_mul(v | 1);
        v ^= v.wrapping_add((v ^ (v >> 7)).wrapping_mul(v | 61));
        f64::from(v ^ (v >> 14)) / 4294967296.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_matches_the_javascript_hook() {
        // First numbers of SIM.seed(1) and SIM.seed(20261224) in V8 (node 22).
        let mut a = Mulberry32::new(1);
        let first: Vec<f64> = (0..3).map(|_| a.next_unit()).collect();
        let mut b = Mulberry32::new(20261224);
        let second = b.next_unit();
        assert_eq!(first, JS_SEED_1);
        assert_eq!(second, JS_SEED_20261224);
    }

    const JS_SEED_1: [f64; 3] = [0.5464560757391155, 0.45955629041418433, 0.2470416973810643];
    const JS_SEED_20261224: f64 = 0.7711050340440124;
}
