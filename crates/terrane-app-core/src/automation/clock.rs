//! The virtual clock of scripts (`--fixed-dt`): every frame advances the app time by the same
//! step, whatever the wall clock does, so animations, timers and recorded frames repeat.

/// Default frame time of scripts without `--fixed-dt` (60 frames per second).
pub const DEFAULT_DT: f64 = 1.0 / 60.0;

/// Frame counter times a fixed step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualClock {
    dt: f64,
    frame: u64,
}

impl Default for VirtualClock {
    fn default() -> Self {
        Self::new(DEFAULT_DT)
    }
}

impl VirtualClock {
    /// A clock at 0 s with step `dt` seconds (invalid steps fall back to [`DEFAULT_DT`];
    /// the step is clamped to 1 ms ... 1 s).
    pub fn new(dt: f64) -> Self {
        let dt = if dt.is_finite() && dt > 0.0 {
            dt.clamp(0.001, 1.0)
        } else {
            DEFAULT_DT
        };
        Self { dt, frame: 0 }
    }

    /// The step in seconds.
    pub fn dt(&self) -> f64 {
        self.dt
    }

    /// Frames counted so far.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// The time of the current frame, seconds (frame x dt, no accumulated rounding).
    pub fn now(&self) -> f64 {
        self.frame as f64 * self.dt
    }

    /// Advance one frame.
    pub fn tick(&mut self) {
        self.frame += 1;
    }

    /// Whole frames that cover `seconds` (at least 1 for a positive time).
    pub fn frames_for(&self, seconds: f64) -> u32 {
        if !(seconds.is_finite() && seconds > 0.0) {
            return 0;
        }
        (seconds / self.dt - 1e-9)
            .ceil()
            .clamp(1.0, u32::MAX as f64) as u32
    }

    /// Frames per second (for encoders of recorded frames).
    pub fn fps(&self) -> f64 {
        1.0 / self.dt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_steps_by_dt_without_drift() {
        let mut c = VirtualClock::new(0.1);
        assert_eq!(c.now(), 0.0);
        for _ in 0..1000 {
            c.tick();
        }
        assert_eq!(c.frame(), 1000);
        assert_eq!(c.now(), 100.0);
        assert_eq!(c.dt(), 0.1);
        assert!((c.fps() - 10.0).abs() < 1e-9);
        assert_eq!(c.frames_for(0.25), 3);
        assert_eq!(c.frames_for(0.3), 3);
        assert_eq!(c.frames_for(0.0), 0);
        assert_eq!(c.frames_for(f64::NAN), 0);
        assert_eq!(c.frames_for(1e-6), 1);
    }

    #[test]
    fn bad_steps_fall_back_or_clamp() {
        assert_eq!(VirtualClock::new(0.0).dt(), DEFAULT_DT);
        assert_eq!(VirtualClock::new(f64::INFINITY).dt(), DEFAULT_DT);
        assert_eq!(VirtualClock::new(-1.0).dt(), DEFAULT_DT);
        assert_eq!(VirtualClock::new(5.0).dt(), 1.0);
        assert_eq!(VirtualClock::new(1e-6).dt(), 0.001);
        assert_eq!(VirtualClock::default().dt(), DEFAULT_DT);
    }
}
