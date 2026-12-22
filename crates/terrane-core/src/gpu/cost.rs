//! CostModel and CostTable, with the static `min_px` model (plan 2.10 "Backend choice").
//!
//! Owner: GP0. GP2 supplies the measured model (a [`CostTable`] from the calibration); B2 reads
//! cost values only through [`CostModel`].

use crate::gpu::types::GpuKernelSpec;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Decides for the Auto policy whether the GPU is worth it for a reference job.
pub trait CostModel: Send + Sync {
    /// `ref_px` is the pixel count of the largest job of the session or build; `bytes_up` and
    /// `bytes_down` the transfers of that job.
    fn prefers_gpu(&self, k: &GpuKernelSpec, ref_px: u64, bytes_up: u64, bytes_down: u64) -> bool;

    /// GPU time of a job in nanoseconds from the calibration, for the build time formula
    /// (B2, plan 2.5 "Build time"); `None` without a calibration. Added by B2 (additive).
    fn gpu_ns(
        &self,
        _k: &GpuKernelSpec,
        _px: u64,
        _bytes_up: u64,
        _bytes_down: u64,
    ) -> Option<f64> {
        None
    }
}

/// The static rule used without a calibration: `ref_px >= min_px^2`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StaticCost;

impl StaticCost {
    /// The rule itself.
    pub fn qualifies(k: &GpuKernelSpec, ref_px: u64) -> bool {
        let side = u64::from(k.min_px);
        ref_px >= side.saturating_mul(side)
    }
}

impl CostModel for StaticCost {
    fn prefers_gpu(&self, k: &GpuKernelSpec, ref_px: u64, _up: u64, _down: u64) -> bool {
        StaticCost::qualifies(k, ref_px)
    }
}

/// Measured per-pixel times of one kernel version.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct KernelCost {
    pub gpu_ns_per_px: f64,
    /// CPU wall time per pixel with the Auto thread count (measured once; the Threads setting
    /// is not read).
    pub cpu_wall_ns_per_px: f64,
}

/// The calibration: transfer rates, fixed cost and per-kernel times (GP2 fills it).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CostTable {
    /// Keyed by `"<type_id>@<kernel_version>"`.
    pub kernels: BTreeMap<String, KernelCost>,
    /// Upload rate in bytes per second.
    pub up_rate: f64,
    /// Readback rate in bytes per second.
    pub down_rate: f64,
    /// Fixed cost of one job in nanoseconds.
    pub t_fixed_ns: f64,
}

/// Auto prefers the GPU when `t_gpu < GPU_ADVANTAGE * t_cpu`.
pub const GPU_ADVANTAGE: f64 = 0.7;

impl CostTable {
    /// The key of a kernel version.
    pub fn key(type_id: &str, kernel_version: u32) -> String {
        format!("{type_id}@{kernel_version}")
    }

    /// Store the measured times of a kernel.
    pub fn set(&mut self, k: &GpuKernelSpec, c: KernelCost) {
        self.kernels
            .insert(Self::key(k.type_id, k.kernel_version), c);
    }

    /// The measured times of a kernel, if calibrated (and the numbers are usable).
    pub fn get(&self, k: &GpuKernelSpec) -> Option<KernelCost> {
        self.kernels
            .get(&Self::key(k.type_id, k.kernel_version))
            .copied()
            .filter(|c| {
                c.gpu_ns_per_px.is_finite()
                    && c.cpu_wall_ns_per_px.is_finite()
                    && c.gpu_ns_per_px >= 0.0
                    && c.cpu_wall_ns_per_px >= 0.0
            })
    }

    /// `(t_gpu, t_cpu)` in nanoseconds for a job, or `None` without a usable calibration.
    /// `t_gpu = t_fixed + up / up_rate + px * gpu_ns_per_px + down / down_rate`,
    /// `t_cpu = px * cpu_wall_ns_per_px`.
    pub fn times(&self, k: &GpuKernelSpec, px: u64, up: u64, down: u64) -> Option<(f64, f64)> {
        let c = self.get(k)?;
        if !(self.up_rate > 0.0 && self.down_rate > 0.0 && self.t_fixed_ns >= 0.0) {
            return None;
        }
        let px = px as f64;
        let t_gpu = self.t_fixed_ns
            + up as f64 / self.up_rate * 1e9
            + px * c.gpu_ns_per_px
            + down as f64 / self.down_rate * 1e9;
        let t_cpu = px * c.cpu_wall_ns_per_px;
        Some((t_gpu, t_cpu))
    }
}

impl CostModel for CostTable {
    /// The Auto rule with the calibration; the static rule for kernels without one.
    fn prefers_gpu(&self, k: &GpuKernelSpec, ref_px: u64, up: u64, down: u64) -> bool {
        match self.times(k, ref_px, up, down) {
            Some((t_gpu, t_cpu)) => t_gpu < GPU_ADVANTAGE * t_cpu,
            None => StaticCost::qualifies(k, ref_px),
        }
    }

    fn gpu_ns(&self, k: &GpuKernelSpec, px: u64, up: u64, down: u64) -> Option<f64> {
        self.times(k, px, up, down).map(|(t_gpu, _)| t_gpu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::types::{MIN_PX_FILTER, MIN_PX_SOURCE};

    fn spec(min_px: u32) -> GpuKernelSpec {
        GpuKernelSpec {
            min_px,
            ..GpuKernelSpec::new("basic.blur", 1, 2)
        }
    }

    #[test]
    fn static_rule_at_the_threshold() {
        let s = spec(MIN_PX_SOURCE);
        assert!(!StaticCost.prefers_gpu(&s, 511 * 512, 0, 0));
        assert!(StaticCost.prefers_gpu(&s, 512 * 512, 0, 0));
        let f = spec(MIN_PX_FILTER);
        assert!(!StaticCost.prefers_gpu(&f, 1023 * 1024, 0, 0));
        assert!(StaticCost.prefers_gpu(&f, 2048 * 2048, 0, 0));
        assert!(StaticCost::qualifies(&spec(u32::MAX), u64::MAX));
    }

    #[test]
    fn table_rule_analytic() {
        let k = spec(MIN_PX_FILTER);
        let mut t = CostTable {
            up_rate: 1e9,   // 1 byte per ns
            down_rate: 1e9, // 1 byte per ns
            t_fixed_ns: 1000.0,
            ..CostTable::default()
        };
        t.set(
            &k,
            KernelCost {
                gpu_ns_per_px: 1.0,
                cpu_wall_ns_per_px: 10.0,
            },
        );
        // px 1000, up 1000, down 1000: t_gpu = 1000 + 1000 + 1000 + 1000 = 4000; t_cpu = 10000
        assert_eq!(t.times(&k, 1000, 1000, 1000), Some((4000.0, 10000.0)));
        assert!(t.prefers_gpu(&k, 1000, 1000, 1000)); // 4000 < 7000
        // px 100, up 4000, down 4000: t_gpu = 1000 + 4000 + 100 + 4000 = 9100; t_cpu = 1000
        assert!(!t.prefers_gpu(&k, 100, 4000, 4000)); // 9100 >= 700
        // other kernel version: no calibration, static rule
        let k2 = GpuKernelSpec {
            kernel_version: 3,
            ..k
        };
        assert_eq!(t.times(&k2, 1000, 0, 0), None);
        assert!(!t.prefers_gpu(&k2, 1000, 0, 0));
        assert!(t.prefers_gpu(&k2, 1024 * 1024, 0, 0));
    }

    #[test]
    fn unusable_calibration_falls_back_to_static() {
        let k = spec(MIN_PX_SOURCE);
        let mut t = CostTable::default(); // rates 0
        t.set(
            &k,
            KernelCost {
                gpu_ns_per_px: 0.1,
                cpu_wall_ns_per_px: 100.0,
            },
        );
        assert_eq!(t.times(&k, 10, 0, 0), None);
        assert!(!t.prefers_gpu(&k, 10, 0, 0));
        t.up_rate = 1.0;
        t.down_rate = 1.0;
        t.set(
            &k,
            KernelCost {
                gpu_ns_per_px: f64::NAN,
                cpu_wall_ns_per_px: 1.0,
            },
        );
        assert!(t.get(&k).is_none());
        assert_eq!(CostTable::key("a.b", 4), "a.b@4");
    }

    #[test]
    fn table_round_trips_as_json() {
        let k = spec(MIN_PX_SOURCE);
        let mut t = CostTable {
            up_rate: 2.5e9,
            down_rate: 1.5e9,
            t_fixed_ns: 2e5,
            ..CostTable::default()
        };
        t.set(
            &k,
            KernelCost {
                gpu_ns_per_px: 0.25,
                cpu_wall_ns_per_px: 3.0,
            },
        );
        let s = serde_json::to_string(&t).expect("serialise");
        let back: CostTable = serde_json::from_str(&s).expect("parse");
        assert_eq!(back, t);
    }
}
