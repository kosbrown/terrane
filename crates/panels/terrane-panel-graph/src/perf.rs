//! UI time of the canvas per frame (plan 4: 300 nodes under 3 ms in a release build; in debug
//! builds the number is reported, not gated).

use std::collections::VecDeque;

/// Frames kept for the median.
pub const WINDOW: usize = 120;
/// The release-build budget for a 300-node graph, milliseconds.
pub const BUDGET_MS: f64 = 3.0;

/// The canvas time of recent frames.
#[derive(Clone, Debug, Default)]
pub struct FrameTimer {
    samples: VecDeque<f64>,
}

impl FrameTimer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one frame's time in milliseconds.
    pub fn push(&mut self, ms: f64) {
        if self.samples.len() == WINDOW {
            self.samples.pop_front();
        }
        self.samples.push_back(ms);
    }

    /// The last frame's time.
    pub fn last(&self) -> Option<f64> {
        self.samples.back().copied()
    }

    /// The median of the recent frames.
    pub fn median(&self) -> Option<f64> {
        percentile(&self.samples.iter().copied().collect::<Vec<_>>(), 0.5)
    }

    /// The 90th percentile of the recent frames.
    pub fn p90(&self) -> Option<f64> {
        percentile(&self.samples.iter().copied().collect::<Vec<_>>(), 0.9)
    }

    /// Number of frames kept.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// True if no frame was timed.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// The `q` quantile (nearest rank) of `v`; `None` when empty.
pub fn percentile(v: &[f64], q: f64) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let i = ((s.len() as f64 - 1.0) * q.clamp(0.0, 1.0)).round() as usize;
    s.get(i).copied()
}

/// True in a release build (the budget is gated only there).
pub const fn gated() -> bool {
    !cfg!(debug_assertions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timer_keeps_a_window_and_gives_quantiles() {
        let mut t = FrameTimer::new();
        assert!(t.is_empty() && t.median().is_none() && t.last().is_none());
        for i in 0..200 {
            t.push(f64::from(i));
        }
        assert_eq!(t.len(), WINDOW);
        assert_eq!(t.last(), Some(199.0));
        assert_eq!(t.median(), Some(140.0));
        assert_eq!(t.p90(), Some(187.0));
        assert_eq!(percentile(&[3.0, 1.0, 2.0], 0.5), Some(2.0));
        assert_eq!(percentile(&[], 0.5), None);
        assert_eq!(gated(), !cfg!(debug_assertions));
    }
}
