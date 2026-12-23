//! The report of `terrane gpu bench`: `terrane-gpu-report.json` (one object, the fields below in
//! this order) and `terrane-gpu-report.md` (the same for people).
//!
//! The first field of the JSON (`notice`) and the first line of the Markdown file say what the
//! numbers are: on a software adapter (lavapipe) "Software adapter: these numbers are not a
//! speed measurement ...", the wording of GP2's calibration summary. The user sends the JSON
//! file back (docs/perf/gpu/README.md).

use serde::{Deserialize, Serialize};
use std::path::Path;
use terrane_core::gpu::types::{AdapterKind, GpuCaps};
use terrane_gpu::calibrate::GpuTimer;
use terrane_gpu::selftest::{KernelResult, Outcome};

/// The report file names `terrane gpu bench` writes into `--out`.
pub const REPORT_JSON: &str = "terrane-gpu-report.json";
pub const REPORT_MD: &str = "terrane-gpu-report.md";
/// `format` of the JSON report.
pub const REPORT_FORMAT: &str = "terrane.gpu-report";
/// `version` of the JSON report. 2: every size row has `timer` (a GPU time can be the whole job).
pub const REPORT_VERSION: u32 = 2;
/// First line of a report made on a software adapter.
pub const SOFTWARE_NOTICE: &str = "Software adapter: these numbers are not a speed measurement \
    (plumbing check only); the calibration and the benchmark mark are not stored.";
/// A single dispatch longer than this is marked (plan 2.10 "Sliced dispatch": strips are sized
/// for 20-50 ms so the desktop stays responsive; 100 ms is twice the upper end).
pub const DISPATCH_LIMIT_MS: f64 = 100.0;

/// The whole report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// What the numbers are (first line of both files).
    pub notice: String,
    pub format: String,
    pub version: u32,
    /// False on a software adapter.
    pub speed_measurement: bool,
    pub terrane_version: String,
    /// Seconds since 1970-01-01 UTC when the benchmark started.
    pub created_unix_s: u64,
    /// `--quick`: 1K only, one timed run each.
    pub quick: bool,
    pub machine: Machine,
    pub adapter: AdapterSummary,
    pub caps: GpuCaps,
    /// The memory heaps (GP1b's one-line description).
    pub heaps: String,
    /// GPU memory budget of the run in bytes.
    pub budget_bytes: u64,
    pub selftest: Vec<SelftestRow>,
    /// Upload and readback rates and the fixed cost of one job; `None` when not measured.
    pub transfers: Option<Transfers>,
    /// ns per pixel of every kernel that passed its self-test, per size.
    pub kernels: Vec<KernelRow>,
    pub longest_dispatch: Option<LongestDispatch>,
    /// The small tiled build on both backends; `None` when it could not run (see `notes`).
    pub tiled_build: Option<TiledBuild>,
    pub thread_scaling: Vec<Scaling>,
    pub stored: Stored,
    /// Steps that could not run, and why.
    pub notes: Vec<String>,
}

/// The machine around the GPU.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    pub os: String,
    pub arch: String,
    /// Cores of this process.
    pub cores: u32,
    /// Threads of the CPU timings of the kernel table (the Auto count of the app and builds).
    pub cpu_threads: u32,
}

/// The adapter of the run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdapterSummary {
    pub name: String,
    pub kind: AdapterKind,
    pub software: bool,
    pub vendor: u32,
    pub device: u32,
    pub driver: String,
    pub driver_info: String,
    /// The store's id of this adapter and driver.
    pub store_id: String,
}

/// One kernel's self-test.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SelftestRow {
    /// `"<type_id>@<kernel_version>"`.
    pub key: String,
    pub label: String,
    /// `passed`, `failed` or `not tested`.
    pub outcome: String,
    /// Largest difference to the CPU, in units of the output's scale.
    pub max_abs: f32,
    pub rms: f32,
    pub outliers: u64,
    pub detail: String,
}

impl SelftestRow {
    /// The row of one self-test result.
    pub fn of(r: &KernelResult) -> Self {
        Self {
            key: format!("{}@{}", r.type_id, r.kernel_version),
            label: r.label.clone(),
            outcome: super::open::outcome_word(r.outcome).into(),
            max_abs: r.record.max_abs,
            rms: r.record.rms,
            outliers: r.record.outliers,
            detail: r.record.detail.clone(),
        }
    }

    /// The kernel failed its self-test (it runs on the CPU).
    pub fn failed(&self) -> bool {
        self.outcome == super::open::outcome_word(Outcome::Failed)
    }
}

/// Transfer rates and the fixed cost of one GPU job.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transfers {
    pub upload_mb_s: f64,
    pub readback_mb_s: f64,
    pub fixed_job_ms: f64,
}

/// One kernel at every measured size.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KernelRow {
    pub key: String,
    pub label: String,
    pub sizes: Vec<SizeTiming>,
}

/// One kernel at one size (GP2's calibration of that kernel at that size).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SizeTiming {
    /// Side of the square job in pixels.
    pub side: u32,
    /// GPU work per pixel (transfers and the fixed cost taken out), the work plus the timing
    /// noise when `timer` is `noise_bound`, or the whole job per pixel when it is `wall_clock`.
    pub gpu_ns_per_px: f64,
    /// Where `gpu_ns_per_px` comes from (reports of version 1: `work`).
    #[serde(default)]
    pub timer: GpuTimer,
    /// CPU node wall time per pixel.
    pub cpu_ns_per_px: f64,
    /// Whole GPU job (transfers included) and CPU node, median, in ms.
    pub gpu_job_ms: f64,
    pub cpu_ms: f64,
    /// `cpu_ms / gpu_job_ms`: above 1 the GPU job is faster than the CPU node.
    pub gpu_speedup: f64,
}

/// The longest single dispatch (strip) of the run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LongestDispatch {
    pub ms: f64,
    /// The kernel whose timing raised the maximum, `transfer probe` or `self-test`.
    pub kernel: String,
    pub side: u32,
    /// Longer than [`DISPATCH_LIMIT_MS`].
    pub over_limit: bool,
    pub limit_ms: f64,
}

/// The small tiled build on both backends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TiledBuild {
    pub res: u32,
    pub tile: u32,
    /// Store tiles of the build (each written once per output layer).
    pub tiles: usize,
    pub cpu_s: f64,
    pub gpu_s: f64,
    /// Nodes the plan put on the GPU in the GPU build (`label: backend`).
    pub gpu_nodes: Vec<String>,
    /// GPU jobs the GPU build ran (0: nothing ran on the GPU).
    pub gpu_jobs: u64,
    /// GPU fallbacks to the CPU recorded by the GPU build.
    pub fallbacks: usize,
    pub outputs: Vec<OutputDiff>,
    /// The largest `max_rel` of all outputs.
    pub largest_difference: f64,
}

/// The difference between the CPU and the GPU file of one output.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputDiff {
    pub file: String,
    /// In the file's units (metres for height, 0..1 for masks).
    pub max_abs: f64,
    pub rms: f64,
    /// The value range of the output (its sidecar), the scale of `max_rel`.
    pub range: f64,
    pub max_rel: f64,
}

/// Thread scaling of one CPU kernel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scaling {
    pub key: String,
    pub label: String,
    pub side: u32,
    pub runs: Vec<ScalingRun>,
}

/// One thread count of a [`Scaling`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScalingRun {
    pub threads: u32,
    pub ms: f64,
    /// Time at 1 thread divided by this time.
    pub speedup: f64,
}

/// What was stored for "Auto after benchmark".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    pub calibration: bool,
    pub benchmark_mark: bool,
    pub store_file: Option<String>,
    /// Why, in a sentence.
    pub reason: String,
}

impl Report {
    /// The JSON file's text.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self)
            .map(|s| s + "\n")
            .unwrap_or_else(|e| format!("{{\"error\": \"{e}\"}}\n"))
    }

    /// Writes the JSON file and the Markdown file.
    pub fn write(&self, json_path: &Path, md_path: &Path) -> std::io::Result<()> {
        std::fs::write(json_path, self.to_json())?;
        std::fs::write(md_path, markdown(self))
    }

    /// A few lines for the terminal.
    pub fn summary(&self, json_path: &Path, md_path: &Path) -> String {
        let mut s = format!("{}\n", self.notice);
        s.push_str(&format!(
            "report: {}\n        {}\n",
            json_path.display(),
            md_path.display()
        ));
        s.push_str(&format!("stored: {}\n", self.stored.reason));
        if let Some(d) = &self.longest_dispatch {
            s.push_str(&format!("longest dispatch: {}\n", dispatch_text(d)));
        }
        if let Some(b) = &self.tiled_build {
            s.push_str(&format!(
                "tiled build: CPU {:.2} s, GPU {:.2} s, largest difference {:.2e} of the range\n",
                b.cpu_s, b.gpu_s, b.largest_difference
            ));
        }
        for n in &self.notes {
            s.push_str(&format!("note: {n}\n"));
        }
        s
    }
}

/// The notice line of a report on an adapter of this kind.
pub fn notice(name: &str, kind: AdapterKind, driver: &str) -> String {
    if kind == AdapterKind::Software {
        SOFTWARE_NOTICE.into()
    } else {
        format!("Terrane GPU benchmark of {name} ({kind:?}, {driver}): measured on this machine.")
    }
}

fn dispatch_text(d: &LongestDispatch) -> String {
    let mark = if d.over_limit {
        format!(" (LONGER THAN {} ms: the desktop may stutter)", d.limit_ms)
    } else {
        String::new()
    };
    format!("{:.1} ms in {} at {} px{mark}", d.ms, d.kernel, d.side)
}

/// The Markdown form. Its first line is [`Report::notice`].
pub fn markdown(r: &Report) -> String {
    let mut s = format!("{}\n\n# Terrane GPU report\n\n", r.notice);
    s.push_str(&adapter_section(r));
    s.push_str(&selftest_section(&r.selftest));
    s.push_str(&kernel_section(r));
    s.push_str(&build_section(r.tiled_build.as_ref()));
    s.push_str(&scaling_section(&r.thread_scaling));
    s.push_str(&format!("## Stored\n\n{}\n", r.stored.reason));
    if !r.notes.is_empty() {
        s.push_str("\n## Notes\n\n");
        for n in &r.notes {
            s.push_str(&format!("- {n}\n"));
        }
    }
    s
}

fn adapter_section(r: &Report) -> String {
    let a = &r.adapter;
    format!(
        "| | |\n|---|---|\n\
         | Adapter | {} |\n| Type | {:?} |\n| Driver | {} {} |\n\
         | Vendor / device | {:#06x} / {:#06x} |\n| Heaps | {} |\n\
         | GPU memory budget | {} MiB |\n| Machine | {} {}, {} cores |\n\
         | Terrane | {} |\n| Quick run | {} |\n\n",
        a.name,
        a.kind,
        a.driver,
        a.driver_info,
        a.vendor,
        a.device,
        r.heaps,
        r.budget_bytes >> 20,
        r.machine.os,
        r.machine.arch,
        r.machine.cores,
        r.terrane_version,
        if r.quick { "yes" } else { "no" },
    )
}

fn selftest_section(rows: &[SelftestRow]) -> String {
    let mut s = String::from(
        "## Self-test\n\n| Kernel | Node | Result | Max | RMS | Detail |\n|---|---|---|---|---|---|\n",
    );
    for t in rows {
        s.push_str(&format!(
            "| {} | {} | {} | {:.2e} | {:.2e} | {} |\n",
            t.key, t.label, t.outcome, t.max_abs, t.rms, t.detail
        ));
    }
    s.push('\n');
    s
}

/// Mark of a GPU ns/px value that is the whole job wall time, and its explanation.
const NOISE_BOUND_MARK: &str = " (bound)";
const NOISE_BOUND_NOTE: &str = "\n\"(bound)\": the GPU work time was smaller than the timing \
    noise in every try. The value is the work time plus the noise (the spread of the timed \
    runs): too high, not too low.\n";
const WALL_CLOCK_MARK: &str = " (whole job)";
const WALL_CLOCK_NOTE: &str = "\n\"(whole job)\": the GPU work time stayed below the plausible \
    floor in every try (the transfer estimate was larger than the job). The value is the whole \
    GPU job per pixel, transfers included: too high, never too low.\n";

fn kernel_section(r: &Report) -> String {
    let mut s = String::from("## Kernels\n\n");
    if let Some(t) = &r.transfers {
        s.push_str(&format!(
            "Upload {:.0} MB/s, readback {:.0} MB/s, fixed cost {:.2} ms per job.\n\n",
            t.upload_mb_s, t.readback_mb_s, t.fixed_job_ms
        ));
    }
    s.push_str(&format!(
        "CPU times with {} threads.\n\n\
         | Kernel | Size | GPU ns/px | CPU ns/px | GPU job ms | CPU ms | GPU speed-up |\n\
         |---|---|---|---|---|---|---|\n",
        r.machine.cpu_threads
    ));
    let (mut noise_bound_rows, mut wall_clock_rows) = (false, false);
    for k in &r.kernels {
        for t in &k.sizes {
            let mark = match t.timer {
                GpuTimer::Work => "",
                GpuTimer::NoiseBound => {
                    noise_bound_rows = true;
                    NOISE_BOUND_MARK
                }
                GpuTimer::WallClock => {
                    wall_clock_rows = true;
                    WALL_CLOCK_MARK
                }
            };
            s.push_str(&format!(
                "| {} | {} | {:.3}{mark} | {:.3} | {:.2} | {:.2} | {:.2}x |\n",
                k.key,
                t.side,
                t.gpu_ns_per_px,
                t.cpu_ns_per_px,
                t.gpu_job_ms,
                t.cpu_ms,
                t.gpu_speedup
            ));
        }
    }
    if noise_bound_rows {
        s.push_str(NOISE_BOUND_NOTE);
    }
    if wall_clock_rows {
        s.push_str(WALL_CLOCK_NOTE);
    }
    if let Some(d) = &r.longest_dispatch {
        s.push_str(&format!(
            "\nLongest single dispatch: {}.\n",
            dispatch_text(d)
        ));
    }
    s.push('\n');
    s
}

fn build_section(b: Option<&TiledBuild>) -> String {
    let Some(b) = b else {
        return "## Tiled build\n\nNot run (see the notes).\n\n".into();
    };
    let mut s = format!(
        "## Tiled build\n\n{} px in {} tiles of {} px: CPU {:.2} s, GPU {:.2} s, \
         {} GPU jobs, {} GPU fallbacks. Planned on the GPU: {}.\n\n\
         | Output | Max difference | RMS | Range | Max / range |\n|---|---|---|---|---|\n",
        b.res,
        b.tiles,
        b.tile,
        b.cpu_s,
        b.gpu_s,
        b.gpu_jobs,
        b.fallbacks,
        if b.gpu_nodes.is_empty() {
            "nothing".to_string()
        } else {
            b.gpu_nodes.join(", ")
        }
    );
    for o in &b.outputs {
        s.push_str(&format!(
            "| {} | {:.3e} | {:.3e} | {} | {:.3e} |\n",
            o.file, o.max_abs, o.rms, o.range, o.max_rel
        ));
    }
    s.push_str(&format!(
        "\nLargest difference: {:.3e} of the output range.\n\n",
        b.largest_difference
    ));
    s
}

fn scaling_section(rows: &[Scaling]) -> String {
    let mut s = String::from(
        "## Thread scaling (CPU)\n\n| Kernel | Size | Threads | ms | Speed-up |\n|---|---|---|---|---|\n",
    );
    for k in rows {
        for run in &k.runs {
            s.push_str(&format!(
                "| {} | {} | {} | {:.2} | {:.2}x |\n",
                k.key, k.side, run.threads, run.ms, run.speedup
            ));
        }
    }
    s.push('\n');
    s
}

#[cfg(test)]
pub mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A report with one row of everything, on an adapter of `kind`.
    pub fn sample(kind: AdapterKind) -> Report {
        let software = kind == AdapterKind::Software;
        Report {
            notice: notice("Test GPU", kind, "drv 1"),
            format: REPORT_FORMAT.into(),
            version: REPORT_VERSION,
            speed_measurement: !software,
            terrane_version: "0.1.0".into(),
            created_unix_s: 1,
            quick: true,
            machine: Machine {
                os: "linux".into(),
                arch: "x86_64".into(),
                cores: 4,
                cpu_threads: 3,
            },
            adapter: AdapterSummary {
                name: "Test GPU".into(),
                kind,
                software,
                vendor: 1,
                device: 2,
                driver: "drv".into(),
                driver_info: "1".into(),
                store_id: "abc".into(),
            },
            caps: GpuCaps::portable("Test GPU", kind),
            heaps: "unknown (test)".into(),
            budget_bytes: 512 << 20,
            selftest: vec![SelftestRow {
                key: "basic.noise@1".into(),
                label: "Noise".into(),
                outcome: "passed".into(),
                max_abs: 1e-7,
                rms: 1e-8,
                outliers: 0,
                detail: String::new(),
            }],
            transfers: Some(Transfers {
                upload_mb_s: 3000.0,
                readback_mb_s: 600.0,
                fixed_job_ms: 0.5,
            }),
            kernels: vec![KernelRow {
                key: "basic.noise@1".into(),
                label: "Noise".into(),
                sizes: vec![SizeTiming {
                    side: 1024,
                    gpu_ns_per_px: 1.0,
                    timer: GpuTimer::Work,
                    cpu_ns_per_px: 4.0,
                    gpu_job_ms: 2.0,
                    cpu_ms: 4.0,
                    gpu_speedup: 2.0,
                }],
            }],
            longest_dispatch: Some(LongestDispatch {
                ms: 120.0,
                kernel: "basic.noise@1".into(),
                side: 4096,
                over_limit: true,
                limit_ms: DISPATCH_LIMIT_MS,
            }),
            tiled_build: Some(TiledBuild {
                res: 256,
                tile: 128,
                tiles: 4,
                cpu_s: 1.0,
                gpu_s: 2.0,
                gpu_nodes: vec!["Noise: gpu".into()],
                gpu_jobs: 4,
                fallbacks: 0,
                outputs: vec![OutputDiff {
                    file: "h.r32".into(),
                    max_abs: 0.5,
                    rms: 0.1,
                    range: 2048.0,
                    max_rel: 0.5 / 2048.0,
                }],
                largest_difference: 0.5 / 2048.0,
            }),
            thread_scaling: vec![Scaling {
                key: "basic.noise@1".into(),
                label: "Noise".into(),
                side: 512,
                runs: vec![ScalingRun {
                    threads: 1,
                    ms: 10.0,
                    speedup: 1.0,
                }],
            }],
            stored: Stored {
                calibration: false,
                benchmark_mark: false,
                store_file: None,
                reason: "not stored (test)".into(),
            },
            notes: vec!["a note".into()],
        }
    }

    #[test]
    fn a_software_report_says_first_that_it_is_not_a_speed_measurement() {
        let r = sample(AdapterKind::Software);
        let md = markdown(&r);
        let first = md.lines().next().unwrap();
        assert!(first.starts_with("Software adapter: these numbers are not a speed measurement"));
        let json = r.to_json();
        let second = json.lines().nth(1).unwrap();
        assert!(second.contains("\"notice\": \"Software adapter: these numbers are not a speed"));
        assert!(!r.speed_measurement);
    }

    #[test]
    fn a_hardware_report_names_the_adapter_first() {
        let md = markdown(&sample(AdapterKind::Discrete));
        assert!(md.starts_with("Terrane GPU benchmark of Test GPU (Discrete, drv 1)"));
        assert!(!md.contains("not a speed measurement"));
    }

    #[test]
    fn the_json_round_trips_and_names_the_adapter_type() {
        let r = sample(AdapterKind::Integrated);
        let v: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
        assert_eq!(v["adapter"]["kind"], "Integrated");
        assert_eq!(v["format"], REPORT_FORMAT);
        let back: Report = serde_json::from_str(&r.to_json()).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn a_wall_clock_gpu_time_is_marked_in_both_files() {
        let mut r = sample(AdapterKind::Discrete);
        assert!(!markdown(&r).contains("(whole job)"));
        r.kernels[0].sizes[0].timer = GpuTimer::WallClock;
        let md = markdown(&r);
        assert!(md.contains("| basic.noise@1 | 1024 | 1.000 (whole job) | 4.000 |"));
        assert!(md.contains("\"(whole job)\": the GPU work time stayed below"));
        let v: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
        assert_eq!(v["kernels"][0]["sizes"][0]["timer"], "wall_clock");
    }

    #[test]
    fn a_noise_bound_gpu_time_is_marked_in_both_files() {
        let mut r = sample(AdapterKind::Discrete);
        assert!(!markdown(&r).contains("(bound)"));
        r.kernels[0].sizes[0].timer = GpuTimer::NoiseBound;
        let md = markdown(&r);
        assert!(md.contains("| basic.noise@1 | 1024 | 1.000 (bound) | 4.000 |"));
        assert!(md.contains("\"(bound)\": the GPU work time was smaller than the timing noise"));
        assert!(!md.contains("(whole job)"));
        let v: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
        assert_eq!(v["kernels"][0]["sizes"][0]["timer"], "noise_bound");
    }

    #[test]
    fn a_version_1_size_row_reads_as_a_work_time() {
        let row: SizeTiming = serde_json::from_str(
            r#"{"side": 1024, "gpu_ns_per_px": 1.0, "cpu_ns_per_px": 4.0,
                "gpu_job_ms": 2.0, "cpu_ms": 4.0, "gpu_speedup": 2.0}"#,
        )
        .unwrap();
        assert_eq!(row.timer, GpuTimer::Work);
    }

    #[test]
    fn markdown_has_every_section_and_marks_a_long_dispatch() {
        let md = markdown(&sample(AdapterKind::Discrete));
        for want in [
            "## Self-test",
            "## Kernels",
            "Upload 3000 MB/s",
            "| basic.noise@1 | 1024 | 1.000 | 4.000 | 2.00 | 4.00 | 2.00x |",
            "LONGER THAN 100 ms",
            "## Tiled build",
            "## Thread scaling (CPU)",
            "## Stored",
            "- a note",
        ] {
            assert!(md.contains(want), "missing `{want}`");
        }
    }

    #[test]
    fn write_puts_both_files_and_summary_lists_them() {
        let dir = tempfile::tempdir().unwrap();
        let (j, m) = (dir.path().join("r.json"), dir.path().join("r.md"));
        let r = sample(AdapterKind::Software);
        r.write(&j, &m).unwrap();
        assert!(j.is_file() && m.is_file());
        let s = r.summary(&j, &m);
        assert!(s.starts_with(SOFTWARE_NOTICE));
        assert!(s.contains("r.json") && s.contains("longest dispatch: 120.0 ms"));
    }
}
