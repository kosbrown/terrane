//! Build estimates: time, memory and disk before the build (plan 2.5 "Build time", "Size
//! arithmetic", "Preflight"; 2.9 "Memory with parallel jobs").
//!
//! Owner: B2. Everything here is arithmetic on numbers the planner collects; nothing evaluates.
//!
//! - **Time**: `seconds = sum over nodes(ns_per_px x pixels x padding_factor) / threads +
//!   gpu_seconds + scratch_bytes / disk_rate`. Nodes planned on the GPU leave the first sum;
//!   their time comes from the calibration through [`crate::gpu::cost::CostModel::gpu_ns`]; a
//!   node without a calibration keeps its CPU figure and the estimate says so.
//! - **Workers**: `min(threads, (budget - tile cache - resident prepare states) /
//!   peak_worker_bytes)`, at least 1.
//! - **Preflight**: refuse when free disk is under 1.1 x (output + scratch + refine levels), or
//!   when the build must have more memory than the computer can give ([`memory_check`]).

use crate::eval::memory::Memory;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Disk write rate of the scratch store in bytes per second. Source: B1 handoff, store
/// `write_tile` measured at 498 MiB/s on the dev machine (page cache); rounded down to 400 MB/s
/// for a real disk.
pub const DISK_RATE: f64 = 400e6;
/// The preflight asks for this factor of the estimated disk use (plan 2.5 step 4).
pub const PREFLIGHT_FACTOR: f64 = 1.1;
/// The RAM LRU of the scratch store (plan 2.5 step 6: 2 GiB).
pub const TILE_CACHE_BYTES: u64 = 2 << 30;
/// lz4 can grow incompressible data by up to 0.4 % (lz4 block format: n + n/255 + 16); the
/// scratch estimate adds 1 % and the 32-byte tile header per tile.
pub const LZ4_GROWTH: f64 = 1.01;
/// Header bytes of one stored tile (B1 `codec::HEADER_BYTES`).
pub const TILE_HEADER_BYTES: u64 = crate::tile::codec::HEADER_BYTES as u64;
/// Tile edge of the size table (plan 2.5).
pub const SIZE_TABLE_TILE: u64 = 2048;

/// One row of the size table of plan 2.5 for a square build of `res` pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeRow {
    pub res: u64,
    pub pixels: u64,
    pub f32_bytes: u64,
    pub u16_bytes: u64,
    pub rgba8_bytes: u64,
    /// Tiles of 2048 pixels.
    pub tiles: u64,
}

/// The size table row of a square build of `res` pixels.
pub fn size_row(res: u64) -> SizeRow {
    let pixels = res * res;
    let per_side = res.div_ceil(SIZE_TABLE_TILE);
    SizeRow {
        res,
        pixels,
        f32_bytes: pixels * 4,
        u16_bytes: pixels * 2,
        rgba8_bytes: pixels * 4,
        tiles: per_side * per_side,
    }
}

/// The time estimate of one node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NodeTime {
    /// CPU seconds of the tile phase and of `prepare` (before dividing by threads).
    pub cpu_seconds: f64,
    /// GPU seconds when the node is planned on the GPU and calibrated.
    pub gpu_seconds: Option<f64>,
}

/// Everything the build tab and `terrane plan` print before a build.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    /// Total wall seconds by the plan formula.
    pub seconds: f64,
    /// CPU part (already divided by the threads).
    pub cpu_seconds: f64,
    pub gpu_seconds: f64,
    pub disk_seconds: f64,
    /// False when a GPU-planned node had no calibration (its CPU figure is used).
    pub gpu_calibrated: bool,
    pub threads: u32,
    /// Bytes of the files the build writes.
    pub output_bytes: u64,
    /// Bytes of the scratch store (output layers, lz4, with headers).
    pub scratch_bytes: u64,
    /// Bytes of refine-level layers.
    pub refine_bytes: u64,
    /// RAM of materialised tiles in flight (`live_rows x tiles_per_row x tile_bytes x channels`).
    pub live_scratch_bytes: u64,
    /// Resident `prepare` states of every Global node.
    pub prepare_bytes: u64,
    /// Peak bytes of one tile worker.
    pub peak_worker_bytes: u64,
    /// The memory budget of the build.
    pub budget: u64,
    /// The tile cache charged against the budget.
    pub tile_cache_bytes: u64,
    /// Tile workers that fit.
    pub workers: u32,
    /// Estimated peak memory: tile cache + prepare states + workers x peak worker, or more when
    /// the engine can keep results (up to the budget).
    pub peak_bytes: u64,
    /// Memory that the build must have: the steps that run one after the other, whatever the
    /// budget and the number of threads are.
    pub least_bytes: u64,
    /// Outputs and work of the largest single job.
    pub largest_job_bytes: u64,
    /// The node that runs when the build needs `least_bytes`.
    pub largest_node: String,
    /// The part of `least_bytes` that the engine counts: the results of the simulations, one
    /// tile, and the tiles that wait for other tiles.
    pub engine_bytes: u64,
    /// Bytes of waiting tiles that stay in memory. The others wait on the disk.
    pub keep_bytes: u64,
    /// Bytes of the waiting tiles on the disk at one time.
    pub spill_bytes: u64,
    /// Copies of finished tiles that the driver holds while it writes them.
    pub copy_bytes: u64,
}

impl Estimate {
    /// The free memory that a build asks for: a tenth more than it must have, for what the nodes
    /// use and no plan can know.
    pub fn needed_bytes(&self) -> u64 {
        self.least_bytes.saturating_add(self.least_bytes / 10)
    }

    /// Bytes the preflight asks for on disk: output + scratch, and the larger of the refine levels
    /// and the waiting tiles. No build writes refine levels now, so the waiting tiles use their
    /// part.
    pub fn disk_bytes(&self) -> u64 {
        self.output_bytes + self.scratch_bytes + self.refine_bytes.max(self.spill_bytes)
    }
}

/// The inputs of the time formula.
#[derive(Clone, Debug, Default)]
pub struct TimeInputs {
    pub nodes: Vec<NodeTime>,
    pub threads: u32,
    pub scratch_bytes: u64,
}

/// `(seconds, cpu, gpu, disk)` by the plan formula.
pub fn time_formula(t: &TimeInputs) -> (f64, f64, f64, f64) {
    let threads = f64::from(t.threads.max(1));
    let mut cpu = 0.0;
    let mut gpu = 0.0;
    for n in &t.nodes {
        match n.gpu_seconds {
            Some(g) => gpu += g,
            None => cpu += n.cpu_seconds,
        }
    }
    let cpu = cpu / threads;
    let disk = t.scratch_bytes as f64 / DISK_RATE;
    (cpu + gpu + disk, cpu, gpu, disk)
}

/// Bytes of scratch for `pixels` of `channels` f32 channels in `tiles` lz4 tiles.
pub fn scratch_bytes(pixels: u64, channels: u64, tiles: u64) -> u64 {
    let raw = pixels.saturating_mul(channels).saturating_mul(4) as f64;
    (raw * LZ4_GROWTH) as u64 + tiles * TILE_HEADER_BYTES
}

/// Free bytes of the file system that holds `path` (or its nearest existing parent), from
/// `df` (the workspace forbids the unsafe `statvfs` call). `None` when `df` is missing or its
/// output cannot be read.
pub fn free_disk_bytes(path: &Path) -> Option<u64> {
    let mut p = path;
    while !p.exists() {
        // A relative path ends in the empty path, which means the working directory.
        p = match p.parent()? {
            q if q.as_os_str().is_empty() => Path::new("."),
            q => q,
        };
    }
    let out = std::process::Command::new("df")
        .args(["-B1", "--output=avail"])
        .arg(p)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .nth(1)?
        .trim()
        .parse()
        .ok()
}

/// The preflight result.
#[derive(Clone, Debug, PartialEq)]
pub enum Preflight {
    Ok { needed: u64, free: Option<u64> },
    Refused { needed: u64, free: u64 },
}

/// Plan 2.5 step 4: refuse when free disk is under 1.1 x the estimated disk use, unless forced.
/// An unknown free size passes (with `free: None`).
pub fn preflight(e: &Estimate, out_dir: &Path, force: bool) -> Preflight {
    let needed = (e.disk_bytes() as f64 * PREFLIGHT_FACTOR) as u64;
    match free_disk_bytes(out_dir) {
        Some(free) if free < needed && !force => Preflight::Refused { needed, free },
        free => Preflight::Ok { needed, free },
    }
}

/// The memory that a build needs against what the computer has: refused when it must
/// have more than [`Memory::room`], unless forced. An unknown memory passes.
pub fn memory_check(e: &Estimate, memory: Option<Memory>, force: bool) -> Preflight {
    let needed = e.needed_bytes();
    match memory.map(|m| m.room()) {
        Some(free) if free < needed && !force => Preflight::Refused { needed, free },
        free => Preflight::Ok { needed, free },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const GIB: u64 = 1 << 30;

    #[test]
    fn size_table_matches_plan() {
        // plan 2.5 "Size arithmetic": res, pixels, f32 layer, u16 layer, RGBA8, 2048 tiles
        let rows: [(u64, u64, u64, u64, u64); 5] = [
            (8192, 67_108_864, 256 << 20, 128 << 20, 16),
            (16_384, 268_435_456, GIB, 512 << 20, 64),
            (32_768, 1_073_741_824, 4 * GIB, 2 * GIB, 256),
            (65_536, 4_294_967_296, 16 * GIB, 8 * GIB, 1024),
            (262_144, 68_719_476_736, 256 * GIB, 128 * GIB, 16_384),
        ];
        for (res, px, f32b, u16b, tiles) in rows {
            let r = size_row(res);
            assert_eq!(
                (r.pixels, r.f32_bytes, r.u16_bytes, r.rgba8_bytes, r.tiles),
                (px, f32b, u16b, f32b, tiles),
                "{res}"
            );
        }
        assert_eq!(size_row(262_144).pixels, 1 << 36);
    }

    #[test]
    fn time_formula_splits_cpu_gpu_and_disk() {
        let t = TimeInputs {
            nodes: vec![
                NodeTime {
                    cpu_seconds: 8.0,
                    gpu_seconds: None,
                },
                NodeTime {
                    cpu_seconds: 100.0,
                    gpu_seconds: Some(2.0),
                },
            ],
            threads: 4,
            scratch_bytes: 400_000_000,
        };
        let (s, cpu, gpu, disk) = time_formula(&t);
        assert_eq!((cpu, gpu, disk), (2.0, 2.0, 1.0));
        assert_eq!(s, 5.0);
    }

    #[test]
    fn scratch_is_an_upper_bound_of_lz4() {
        let s = scratch_bytes(1 << 20, 1, 4);
        assert!(s >= (4u64 << 20) + 4 * 32);
        let e = Estimate {
            output_bytes: 1,
            scratch_bytes: 2,
            refine_bytes: 3,
            ..Estimate::default()
        };
        assert_eq!(e.disk_bytes(), 6);
    }

    #[test]
    fn a_build_that_the_memory_cannot_hold_is_refused() {
        let computer = |available: u64| {
            Some(Memory {
                total: 16 * GIB,
                available,
            })
        };
        let e = Estimate {
            least_bytes: 10 * GIB,
            ..Estimate::default()
        };
        let needed = 11 * GIB;
        // the last GiB is not for the build
        assert_eq!(
            memory_check(&e, computer(11 * GIB), false),
            Preflight::Refused {
                needed,
                free: 10 * GIB
            }
        );
        for (memory, force) in [
            (computer(12 * GIB), false),
            (computer(GIB), true),
            (None, false),
        ] {
            let got = memory_check(&e, memory, force);
            assert!(matches!(got, Preflight::Ok { .. }), "{got:?}");
        }
    }

    #[test]
    fn preflight_reads_free_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let free = free_disk_bytes(&tmp.path().join("not/yet")).unwrap();
        assert!(free > 0);
        // a relative folder that does not exist yet is measured in the working directory
        assert!(free_disk_bytes(Path::new("not-yet-built/out")).is_some());
        let huge_rel = Estimate {
            output_bytes: u64::MAX / 4,
            ..Estimate::default()
        };
        assert!(matches!(
            preflight(&huge_rel, Path::new("not-yet-built"), false),
            Preflight::Refused { .. }
        ));
        let small = Estimate::default();
        assert!(matches!(
            preflight(&small, tmp.path(), false),
            Preflight::Ok { .. }
        ));
        let huge = Estimate {
            output_bytes: u64::MAX / 4,
            ..Estimate::default()
        };
        assert!(matches!(
            preflight(&huge, tmp.path(), false),
            Preflight::Refused { .. }
        ));
        assert!(matches!(
            preflight(&huge, tmp.path(), true),
            Preflight::Ok { .. }
        ));
    }
}
