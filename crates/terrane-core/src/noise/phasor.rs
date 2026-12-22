//! Phasor noise: stripes of even contrast from the phase of a complex Gabor noise (HL22).
//!
//! Owner: HL22. The impulses, kernels, octaves and wave directions are those of
//! [`super::gabor`].
//!
//! Method (Tricard, Efremov, Zanni, Neyret, Martínez and Lefebvre 2019, "Procedural phasor
//! noise", ACM Transactions on Graphics 38(4), SIGGRAPH): the complex Gabor kernels
//! `w_i bell(|d|) exp(2 pi i F d . omega_i)` are summed to `G = re + i im`. Gabor noise is
//! `re`, whose contrast fades wherever kernels cancel. Phasor noise keeps only the phase
//! `phi = arg G` and outputs a periodic profile of it, here `sin phi = im / |G|`: stripes at the
//! period with full contrast everywhere, oriented like the kernels. Where `|G|` is 0 the phase
//! is undefined (the paper's singular points, where stripes end or fork); there the value is 0.
//!
//! Octaves are summed with the amplitudes of the fBm plan and normalised by their sum, so the
//! value stays in `[-1, 1]` without a limiter.

use super::fbm::FbmPlan;
use super::gabor::{WavePlan, WaveShape};
use super::value::WPos;

/// Below this squared magnitude of the kernel sum the phase is taken as undefined (value 0).
/// The sums are of order 1, so this only catches exact cancellation and underflow.
pub const MIN_MAGNITUDE2: f32 = 1e-20;

/// Phasor noise, ready to evaluate.
#[derive(Clone, Debug, PartialEq)]
pub struct PhasorPlan {
    pub waves: WavePlan,
}

impl PhasorPlan {
    /// The plan with the octaves of `plan` and the waves of `shape`.
    pub fn new(plan: &FbmPlan, shape: WaveShape) -> Self {
        Self {
            waves: WavePlan::new(plan, shape),
        }
    }

    /// The value at `w`, in `[-1, 1]`.
    pub fn eval(&self, w: WPos) -> f32 {
        self.waves.sum(w, phase_sine) * self.waves.norm
    }

    /// The values at many positions: `out[i] = self.eval(ps[i])`, the same bits.
    pub fn eval_many(&self, ps: &[WPos], out: &mut [f32]) {
        self.waves.sum_many(ps, out, phase_sine);
        for v in out.iter_mut() {
            *v *= self.waves.norm;
        }
    }
}

/// `sin(arg G) = im / |G|` of a complex kernel sum `G = [re, im]`, 0 where `G` vanishes.
#[inline]
pub fn phase_sine(kernel_sum: [f32; 2]) -> f32 {
    let [re, im] = kernel_sum;
    let magnitude2 = re * re + im * im;
    if magnitude2 < MIN_MAGNITUDE2 {
        return 0.0;
    }
    (im / magnitude2.sqrt()).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise::gabor::tests::{fbm_plan, power_spectrum, sample_grid, signed_bin};

    #[test]
    fn phase_sine_has_full_contrast_and_handles_zero() {
        assert_eq!(phase_sine([0.0, 0.0]), 0.0);
        assert_eq!(phase_sine([0.0, 1e-3]), 1.0);
        assert_eq!(phase_sine([2.0, 0.0]), 0.0);
        assert!((phase_sine([1.0, 1.0]) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    }

    #[test]
    fn many_positions_give_the_bits_of_one_position() {
        let shape = WaveShape::new(-45.0, 0.9, 0.3).unwrap();
        let plan = PhasorPlan::new(&fbm_plan(250.0, 4, 2), shape);
        let ps: Vec<WPos> = (0..256)
            .map(|i| WPos::from_metres(90 + 5 * i, -40 - (i / 64) * 11))
            .collect();
        let mut many = vec![0.0; ps.len()];
        plan.eval_many(&ps, &mut many);
        for (p, v) in ps.iter().zip(&many) {
            assert_eq!(v.to_bits(), plan.eval(*p).to_bits());
        }
    }

    /// Unlike Gabor noise, one octave of phasor noise keeps its contrast: most samples are
    /// near the crests or troughs of a sine (a sine has 50% of its values beyond +-0.707).
    #[test]
    fn one_octave_keeps_full_contrast() {
        let shape = WaveShape::new(0.0, 1.0, 0.5).unwrap();
        let plan = PhasorPlan::new(&fbm_plan(64.0, 1, 4), shape);
        let values = sample_grid(96, 3, |w| plan.eval(w));
        let strong = values.iter().filter(|v| v.abs() > 0.7).count();
        assert!(strong as f32 > 0.4 * values.len() as f32, "{strong}");
        assert!(values.iter().all(|v| (-1.0..=1.0).contains(v)));
    }

    /// The stripes run along the direction: crests along north put the power at `+-F` along x.
    #[test]
    fn stripes_put_their_power_at_the_period_across_the_crests() {
        const N: usize = 128;
        let period_m = 64.0;
        let shape = WaveShape::new(0.0, 1.0, 0.5).unwrap();
        let plan = PhasorPlan::new(&fbm_plan(period_m, 1, 9), shape);
        let values = sample_grid(N as u32, 4, |w| plan.eval(w));
        let power = power_spectrum(&values, N);
        let f0 = N as f32 * 4.0 / period_m;
        let (mut near, mut total) = (0.0f32, 0.0f32);
        for (i, p) in power.iter().enumerate() {
            let (fx, fy) = (signed_bin(i % N, N), signed_bin(i / N, N));
            total += p;
            if (fx.abs() - f0).abs() <= 0.5 * f0 && fy.abs() <= 0.5 * f0 {
                near += p;
            }
        }
        // the phase profile is not band-limited (the singular points spread some power)
        assert!(near > 0.75 * total, "{near} of {total}");
    }
}
