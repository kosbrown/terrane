//! The measured cost model (plan 2.10 "Backend choice", package GP2).
//!
//! [`MeasuredCost`] is the [`CostModel`] the engine gets once a calibration is stored for the
//! adapter and driver (`terrane-gpu`'s `calibrate` and `store` modules make the [`CostTable`]).
//! Auto prefers the GPU for a kernel when, for the reference job (the largest job of the
//! session's top rung or of the build),
//!
//! `t_gpu = t_fixed + up / up_rate + px * gpu_ns_per_px + down / down_rate < 0.7 * t_cpu`,
//! `t_cpu = px * cpu_wall_ns_per_px`.
//!
//! `cpu_wall_ns_per_px` was measured once with the Auto thread count and is stored. The model
//! has no thread input at all: it never reads the Threads setting, so the same graph gets the
//! same plan for every thread count. A kernel without a usable calibration falls back to the
//! static `min_px` rule of GP0 ([`StaticCost`]); the static model stays the default when no
//! calibration exists (the measured model is second on the cut list).

use crate::gpu::cost::{CostModel, CostTable, GPU_ADVANTAGE, StaticCost};
use crate::gpu::types::GpuKernelSpec;
use std::fmt;

/// Why the cost model chose what it chose (for the node inspector and `terrane plan`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CostVerdict {
    /// From the calibration: the two estimated times in nanoseconds.
    Measured {
        t_gpu_ns: f64,
        t_cpu_ns: f64,
        gpu: bool,
    },
    /// No usable calibration for this kernel: the static `min_px` rule.
    Static { min_px: u32, gpu: bool },
}

impl CostVerdict {
    /// True when the GPU is preferred.
    pub fn prefers_gpu(&self) -> bool {
        match *self {
            CostVerdict::Measured { gpu, .. } | CostVerdict::Static { gpu, .. } => gpu,
        }
    }
}

impl fmt::Display for CostVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            CostVerdict::Measured {
                t_gpu_ns,
                t_cpu_ns,
                gpu,
            } => write!(
                f,
                "{}: GPU about {:.1} ms, CPU about {:.1} ms (from the calibration, estimate)",
                if gpu { "GPU" } else { "CPU" },
                t_gpu_ns / 1e6,
                t_cpu_ns / 1e6
            ),
            CostVerdict::Static { min_px, gpu } => write!(
                f,
                "{}: no calibration, the job is {} {min_px} x {min_px} px",
                if gpu { "GPU" } else { "CPU" },
                if gpu { "at least" } else { "smaller than" }
            ),
        }
    }
}

/// The measured cost model: a calibration table behind the [`CostModel`] trait.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeasuredCost {
    table: CostTable,
}

impl MeasuredCost {
    /// The model of a calibration table.
    pub fn new(table: CostTable) -> Self {
        Self { table }
    }

    /// The table this model reads.
    pub fn table(&self) -> &CostTable {
        &self.table
    }

    /// True if the table has usable rates (positive upload and readback rates, a fixed cost of
    /// at least 0) and at least one kernel.
    pub fn is_usable(&self) -> bool {
        let t = &self.table;
        t.up_rate.is_finite()
            && t.down_rate.is_finite()
            && t.t_fixed_ns.is_finite()
            && t.up_rate > 0.0
            && t.down_rate > 0.0
            && t.t_fixed_ns >= 0.0
            && !t.kernels.is_empty()
    }

    /// The decision for one kernel and reference job, with its reason.
    pub fn verdict(&self, k: &GpuKernelSpec, ref_px: u64, up: u64, down: u64) -> CostVerdict {
        match self.table.times(k, ref_px, up, down) {
            Some((t_gpu_ns, t_cpu_ns)) if t_gpu_ns.is_finite() && t_cpu_ns.is_finite() => {
                CostVerdict::Measured {
                    t_gpu_ns,
                    t_cpu_ns,
                    gpu: t_gpu_ns < GPU_ADVANTAGE * t_cpu_ns,
                }
            }
            _ => CostVerdict::Static {
                min_px: k.min_px,
                gpu: StaticCost::qualifies(k, ref_px),
            },
        }
    }

    /// The table as JSON (it is stored inside the calibration record).
    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.table).unwrap_or_default()
    }

    /// A model from JSON; an error for text that is not a cost table.
    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str::<CostTable>(s)
            .map(Self::new)
            .map_err(|e| format!("cost table: {e}"))
    }
}

impl CostModel for MeasuredCost {
    fn prefers_gpu(&self, k: &GpuKernelSpec, ref_px: u64, bytes_up: u64, bytes_down: u64) -> bool {
        self.verdict(k, ref_px, bytes_up, bytes_down).prefers_gpu()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::cost::KernelCost;
    use crate::gpu::types::{MIN_PX_FILTER, MIN_PX_SOURCE};

    fn noise() -> GpuKernelSpec {
        GpuKernelSpec {
            min_px: MIN_PX_SOURCE,
            ..GpuKernelSpec::new("basic.noise", 1, 1)
        }
    }

    /// A made-up table of a mid-range discrete adapter (not a measurement).
    fn synthetic() -> CostTable {
        let mut t = CostTable {
            up_rate: 5e9,
            down_rate: 5e9,
            t_fixed_ns: 1e6,
            ..CostTable::default()
        };
        t.set(
            &noise(),
            KernelCost {
                gpu_ns_per_px: 0.05,
                cpu_wall_ns_per_px: 20.0,
            },
        );
        t
    }

    #[test]
    fn small_session_cpu_large_job_gpu() {
        let m = MeasuredCost::new(synthetic());
        assert!(m.is_usable());
        let k = noise();
        // a source: nothing uploaded, one f32 layer read back
        let px256 = 256 * 256;
        let v = m.verdict(&k, px256, 0, px256 * 4);
        assert!(matches!(v, CostVerdict::Measured { gpu: false, .. }), "{v}");
        assert!(!m.prefers_gpu(&k, px256, 0, px256 * 4));
        let px4k = 4096 * 4096;
        let v = m.verdict(&k, px4k, 0, px4k * 4);
        assert!(matches!(v, CostVerdict::Measured { gpu: true, .. }), "{v}");
        assert!(m.prefers_gpu(&k, px4k, 0, px4k * 4));
        assert!(v.to_string().starts_with("GPU: GPU about"));
    }

    #[test]
    fn the_rule_is_exactly_seven_tenths() {
        let k = noise();
        let mut t = CostTable {
            up_rate: 1e9,
            down_rate: 1e9,
            t_fixed_ns: 0.0,
            ..CostTable::default()
        };
        t.set(
            &k,
            KernelCost {
                gpu_ns_per_px: 7.0,
                cpu_wall_ns_per_px: 10.0,
            },
        );
        // t_gpu = 7 px, 0.7 t_cpu = 7 px: not strictly less, CPU
        assert!(!MeasuredCost::new(t.clone()).prefers_gpu(&k, 1000, 0, 0));
        t.set(
            &k,
            KernelCost {
                gpu_ns_per_px: 6.9,
                cpu_wall_ns_per_px: 10.0,
            },
        );
        assert!(MeasuredCost::new(t).prefers_gpu(&k, 1000, 0, 0));
    }

    #[test]
    fn without_calibration_the_static_rule() {
        let m = MeasuredCost::default();
        assert!(!m.is_usable());
        let k = GpuKernelSpec {
            min_px: MIN_PX_FILTER,
            ..GpuKernelSpec::new("basic.blur", 1, 1)
        };
        let v = m.verdict(&k, 1000 * 1000, 0, 0);
        assert_eq!(
            v,
            CostVerdict::Static {
                min_px: MIN_PX_FILTER,
                gpu: false
            }
        );
        assert!(v.to_string().contains("smaller than 1024 x 1024"));
        assert!(m.prefers_gpu(&k, 1024 * 1024, 0, 0));
        // a kernel the calibration does not know uses the static rule too
        let m = MeasuredCost::new(synthetic());
        assert!(matches!(
            m.verdict(&k, 4096 * 4096, 0, 0),
            CostVerdict::Static { gpu: true, .. }
        ));
    }

    #[test]
    fn json_round_trip_and_bad_input() {
        let m = MeasuredCost::new(synthetic());
        let back = MeasuredCost::from_json(&m.to_json()).expect("parse");
        assert_eq!(back, m);
        assert!(MeasuredCost::from_json("{not json").is_err());
        assert!(MeasuredCost::from_json("[]").is_err());
    }

    #[test]
    fn non_finite_numbers_never_pick_the_gpu_by_accident() {
        let k = noise();
        let mut t = synthetic();
        t.up_rate = f64::INFINITY;
        let m = MeasuredCost::new(t);
        assert!(!m.is_usable());
        // static rule: 256 px is below 512
        assert!(!m.prefers_gpu(&k, 256 * 256, 0, 0));
    }
}
