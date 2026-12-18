//! Domain warp: moves the world position by a noise displacement before another noise reads it.
//!
//! Owner: E3. Coordinates and their fixed-point steps: [`super::value`].
//!
//! A warp holds two fractal sums (x and y, with salts `salt ^ SALT_X`, `salt ^ SALT_Y`) and an
//! amplitude in metres. One iteration: `q = w + amp * (nx(w), ny(w))`; with `n` iterations the
//! displacement is read at the previous result: `q_{i+1} = w + amp * n(q_i)`. The displacement is
//! turned into Q32.32 metres by step 8 (`floor` as an integer, the exact f32 fraction to 24 bits)
//! and added to the fixed-point position, so a warp never puts a world position into an f32.

use super::fbm::{Fbm, FbmPlan};
use super::value::WPos;
use crate::error::NodeError;

/// Salt mixed into the x displacement noise.
pub const SALT_X: u32 = 0x1B87_3593;
/// Salt mixed into the y displacement noise.
pub const SALT_Y: u32 = 0x5C4B_B39D;
/// The most warp iterations.
pub const MAX_ITERATIONS: u32 = 4;

/// A domain warp.
#[derive(Clone, Debug, PartialEq)]
pub struct Warp {
    pub x: FbmPlan,
    pub y: FbmPlan,
    /// Amplitude in metres (finite, `|amp| <= 2^30`).
    pub amp_m: f32,
    /// Iterations, 1..=[`MAX_ITERATIONS`].
    pub iterations: u32,
}

impl Warp {
    /// A warp whose displacement noises are `base` with the salts of x and y.
    pub fn new(base: &Fbm, amp_m: f32, iterations: u32) -> Result<Self, NodeError> {
        if !(amp_m.is_finite() && amp_m.abs() <= 1_073_741_824.0) {
            return Err(NodeError::bad_param("warp_amount", "must be finite"));
        }
        if !(1..=MAX_ITERATIONS).contains(&iterations) {
            return Err(NodeError::bad_param("warp_iterations", "must lie in 1..4"));
        }
        let mut bx = *base;
        bx.key = base.key.with_salt(base.key.salt ^ SALT_X);
        let mut by = *base;
        by.key = base.key.with_salt(base.key.salt ^ SALT_Y);
        Ok(Self {
            x: bx.plan()?,
            y: by.plan()?,
            amp_m,
            iterations,
        })
    }

    /// The displacement in metres read at `q`.
    pub fn displacement(&self, q: WPos) -> [f32; 2] {
        [self.amp_m * self.x.eval(q), self.amp_m * self.y.eval(q)]
    }

    /// The warped position of `w`.
    pub fn apply(&self, w: WPos) -> WPos {
        let mut q = w;
        for _ in 0..self.iterations {
            q = w.displaced(self.displacement(q));
        }
        q
    }

    /// The warped positions of many positions: `out[i] = self.apply(ps[i])`, the same bits,
    /// filled up to the shorter length. The displacement noises go through
    /// [`FbmPlan::eval_many`], which is faster for nearby positions in order (a row of pixels).
    pub fn apply_many(&self, ps: &[WPos], out: &mut [WPos]) {
        let n = ps.len().min(out.len());
        let (ps, out) = (&ps[..n], &mut out[..n]);
        out.copy_from_slice(ps);
        let mut vx = vec![0.0f32; n];
        let mut vy = vec![0.0f32; n];
        for _ in 0..self.iterations {
            self.x.eval_many(out, &mut vx);
            self.y.eval_many(out, &mut vy);
            for (((q, w), dx), dy) in out.iter_mut().zip(ps).zip(&vx).zip(&vy) {
                *q = w.displaced([self.amp_m * dx, self.amp_m * dy]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::fbm::{Basis, FbmMode, render};
    use super::super::value::{NoiseKey, q32_from_f32_signed};
    use super::*;
    use crate::eval::threads::EvalPool;
    use crate::field::{Field, FieldKind};
    use crate::region::Region;

    fn base() -> Fbm {
        Fbm::new(
            NoiseKey::new(99, 4),
            Basis::Gradient,
            FbmMode::Standard,
            200.0,
            4,
            2.0,
            0.5,
        )
        .expect("fbm")
    }

    #[test]
    fn settings_are_checked() {
        assert!(Warp::new(&base(), f32::NAN, 1).is_err());
        assert!(Warp::new(&base(), 10.0, 0).is_err());
        assert!(Warp::new(&base(), 10.0, 5).is_err());
        let w = Warp::new(&base(), 10.0, 2).expect("warp");
        assert_ne!(w.x, w.y);
    }

    #[test]
    fn zero_amount_is_identity_and_one_iteration_is_the_displacement() {
        let p = WPos::new(123_456_789_012, -98_765_432_109);
        assert_eq!(Warp::new(&base(), 0.0, 3).expect("warp").apply(p), p);
        let w = Warp::new(&base(), 25.0, 1).expect("warp");
        let d = w.displacement(p);
        let q = w.apply(p);
        assert_eq!(q.x - p.x, q32_from_f32_signed(d[0]));
        assert_eq!(q.y - p.y, q32_from_f32_signed(d[1]));
        assert!(d[0].abs() <= 25.0 && d[1].abs() <= 25.0);
        assert!(d[0] != 0.0 || d[1] != 0.0);
    }

    #[test]
    fn warped_noise_is_deterministic_and_thread_independent() {
        let w = Warp::new(&base(), 40.0, 2).expect("warp");
        let n = base().plan().expect("plan");
        let r = Region::on_grid(4.0, -60, 10, 128, 96);
        let run = |t: u32| {
            EvalPool::new("e3-warp", t, 0).expect("pool").install(|| {
                let mut f = Field::new(FieldKind::Height, r);
                render(&mut f, |p| n.eval(w.apply(p))).expect("render");
                f
            })
        };
        let a = run(1);
        assert!(a.bits_eq(&run(4)));
        assert!(a.all_finite());
        // The far corner of a 256K grid stays finite.
        let r = Region::on_grid(0.0625, 262_100, 262_100, 44, 44);
        let mut f = Field::new(FieldKind::Height, r);
        render(&mut f, |p| n.eval(w.apply(p))).expect("render");
        assert!(f.all_finite());
    }
}
