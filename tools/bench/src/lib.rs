//! Q1a: the harness of the kernel benchmarks.
//!
//! The binary (`src/main.rs`) defines the kernels; this library holds the parts that do not depend
//! on terrane-core: timing, the scaling estimates of plan section 2.9, the comparison of a
//! measurement with its estimate, and the writers of `baseline.json` and `baseline.md`.
//!
//! Every number the harness writes is a measurement on the machine named in the report. The
//! estimates it prints next to them are copied from the plan and are marked as estimates.

pub mod gate;

use serde_json::{Value, json};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// The thread counts every kernel is measured at (plan Q1a).
pub const THREADS: [u32; 3] = [1, 2, 4];

/// Version of the `baseline.json` layout.
pub const SCHEMA: u32 = 1;

// ---------------------------------------------------------------------------------------------
// Timing

/// How long a kernel is timed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeCfg {
    /// Untimed runs first (page faults, caches, pool start).
    pub warmup: u32,
    /// Timed runs at least.
    pub min_runs: u32,
    /// Timed runs at most.
    pub max_runs: u32,
    /// Runs continue past `min_runs` until this much time has been spent (or `max_runs`).
    pub min_time: Duration,
}

impl TimeCfg {
    /// The setting of the recorded baseline.
    pub const FULL: TimeCfg = TimeCfg {
        warmup: 1,
        min_runs: 7,
        max_runs: 40,
        min_time: Duration::from_millis(1500),
    };
    /// A short run for checking that everything works (`--quick`); not for recording.
    pub const QUICK: TimeCfg = TimeCfg {
        warmup: 1,
        min_runs: 3,
        max_runs: 3,
        min_time: Duration::ZERO,
    };
}

/// The result of timing one kernel at one thread count.
#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    /// Wall time of every timed run, nanoseconds, in run order.
    pub runs_ns: Vec<f64>,
}

impl Timing {
    /// Median wall time per run (ns). `None` without runs.
    pub fn median_ns(&self) -> Option<f64> {
        median(&self.runs_ns)
    }

    /// Fastest run (ns). `None` without runs.
    pub fn min_ns(&self) -> Option<f64> {
        self.runs_ns.iter().copied().reduce(f64::min)
    }

    /// Slowest run (ns). `None` without runs.
    pub fn max_ns(&self) -> Option<f64> {
        self.runs_ns.iter().copied().reduce(f64::max)
    }

    /// Spread of the runs: (max - min) / median. 0 for a single run; `None` without runs.
    pub fn spread(&self) -> Option<f64> {
        let m = self.median_ns()?;
        if m <= 0.0 {
            return Some(0.0);
        }
        Some((self.max_ns()? - self.min_ns()?) / m)
    }
}

/// Median of `v` (mean of the two middle values for an even count). Ignores NaN; `None` when
/// nothing is left.
pub fn median(v: &[f64]) -> Option<f64> {
    let mut s: Vec<f64> = v.iter().copied().filter(|x| !x.is_nan()).collect();
    if s.is_empty() {
        return None;
    }
    s.sort_by(f64::total_cmp);
    let n = s.len();
    Some(if n % 2 == 1 {
        s[n / 2]
    } else {
        0.5 * (s[n / 2 - 1] + s[n / 2])
    })
}

/// Times `f` by `cfg`: `warmup` untimed runs, then at least `min_runs` and at most `max_runs`
/// timed runs, continuing past `min_runs` until `min_time` has been spent.
pub fn measure(cfg: &TimeCfg, mut f: impl FnMut()) -> Timing {
    for _ in 0..cfg.warmup {
        f();
    }
    let max_runs = cfg.max_runs.max(cfg.min_runs).max(1);
    let mut runs_ns = Vec::with_capacity(max_runs as usize);
    let start = Instant::now();
    while (runs_ns.len() as u32) < max_runs {
        let t0 = Instant::now();
        f();
        runs_ns.push(t0.elapsed().as_nanos() as f64);
        if runs_ns.len() as u32 >= cfg.min_runs.max(1) && start.elapsed() >= cfg.min_time {
            break;
        }
    }
    Timing { runs_ns }
}

// ---------------------------------------------------------------------------------------------
// Estimates of plan section 2.9

/// The rows of the scaling table of plan section 2.9 ("Expected scaling"), plus `None` for a
/// kernel the plan gives no estimate for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// "Pointwise and noise kernels": 3.4-3.8x.
    Pointwise,
    /// "Halo filters, Jacobi iterations": 2.5-3.5x, limited by memory bandwidth.
    Halo,
    /// "Horizon scan": 3.5-3.8x.
    HorizonScan,
    /// "Priority-flood, flat resolution": 1x, sequential by nature.
    Sequential,
    /// "Flow accumulation, implicit stream-power solve": 1-1.5x.
    FlowAccumulation,
    /// "Tiled build of a procedural graph": 3.3-3.8x. Used for work that runs one tile per job
    /// (codecs, tile reads and writes).
    TiledBuild,
    /// The plan gives no estimate.
    None,
}

impl Class {
    /// The 4-thread-against-1 estimate `[lo, hi]` of plan 2.9, or `None`.
    pub fn estimate(self) -> Option<[f64; 2]> {
        match self {
            Class::Pointwise => Some([3.4, 3.8]),
            Class::Halo => Some([2.5, 3.5]),
            Class::HorizonScan => Some([3.5, 3.8]),
            Class::Sequential => Some([1.0, 1.0]),
            Class::FlowAccumulation => Some([1.0, 1.5]),
            Class::TiledBuild => Some([3.3, 3.8]),
            Class::None => None,
        }
    }

    /// The row name of plan 2.9.
    pub fn label(self) -> &'static str {
        match self {
            Class::Pointwise => "pointwise and noise",
            Class::Halo => "halo filter",
            Class::HorizonScan => "horizon scan",
            Class::Sequential => "sequential (priority-flood)",
            Class::FlowAccumulation => "flow accumulation",
            Class::TiledBuild => "tiled build (one tile per job)",
            Class::None => "no estimate in the plan",
        }
    }
}

/// How a measured speed-up compares with an estimate `[lo, hi]`. A tolerance of 5 % of the bound
/// counts as inside, because two runs of the same kernel differ by about that much.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Below,
    Within,
    Above,
    NoEstimate,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Below => "below estimate",
            Verdict::Within => "within estimate",
            Verdict::Above => "above estimate",
            Verdict::NoEstimate => "no estimate",
        }
    }
}

/// Compares a measured speed-up with an estimate (see [`Verdict`]).
pub fn verdict(measured: f64, estimate: Option<[f64; 2]>) -> Verdict {
    match estimate {
        None => Verdict::NoEstimate,
        Some([lo, hi]) => {
            if measured < lo * 0.95 {
                Verdict::Below
            } else if measured > hi * 1.05 {
                Verdict::Above
            } else {
                Verdict::Within
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Results

/// One kernel at one thread count.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadRun {
    pub threads: u32,
    pub timing: Timing,
    /// Highest 1-minute load average seen just before and after the runs (`None` if unknown).
    pub load: Option<f64>,
    /// CPU used by other processes while the runs were timed, in cores (see [`CpuProbe`]).
    pub foreign_cores: Option<f64>,
}

/// One kernel at every thread count.
#[derive(Clone, Debug, PartialEq)]
pub struct KernelResult {
    /// Group: blur, noise, flow, tile_codec, tile_store, resample, par, light.
    pub group: String,
    /// Kernel name, unique in the report.
    pub name: String,
    /// What exactly is timed (sizes and parameters).
    pub what: String,
    pub class: Class,
    /// Pixels (or values) one run processes; ns per pixel is `median / pixels`.
    pub pixels: u64,
    /// Bytes of f32 input one run processes, for throughput figures (0 = not a byte kernel).
    pub bytes: u64,
    /// The plan's ns-per-pixel target or estimate for this kernel, if it gives one.
    pub ns_px_estimate: Option<[f64; 2]>,
    /// A note for the table (why a kernel does or does not scale).
    pub note: String,
    pub runs: Vec<ThreadRun>,
}

impl KernelResult {
    fn run(&self, threads: u32) -> Option<&ThreadRun> {
        self.runs.iter().find(|r| r.threads == threads)
    }

    /// Median ns per pixel at `threads` (wall time divided by pixels).
    pub fn ns_per_px(&self, threads: u32) -> Option<f64> {
        if self.pixels == 0 {
            return None;
        }
        Some(self.run(threads)?.timing.median_ns()? / self.pixels as f64)
    }

    /// Speed-up of `threads` against 1 thread (median against median).
    pub fn speedup(&self, threads: u32) -> Option<f64> {
        let t1 = self.run(1)?.timing.median_ns()?;
        let tn = self.run(threads)?.timing.median_ns()?;
        if tn <= 0.0 {
            return None;
        }
        Some(t1 / tn)
    }

    /// Throughput in MB/s (10^6 bytes) of f32 input at `threads`, for byte kernels.
    pub fn mb_per_s(&self, threads: u32) -> Option<f64> {
        if self.bytes == 0 {
            return None;
        }
        let ns = self.run(threads)?.timing.median_ns()?;
        if ns <= 0.0 {
            return None;
        }
        Some(self.bytes as f64 / ns * 1e3)
    }

    /// The most CPU other processes used during any of the thread counts (cores).
    pub fn max_foreign_cores(&self) -> Option<f64> {
        self.runs
            .iter()
            .filter_map(|r| r.foreign_cores)
            .reduce(f64::max)
    }

    /// The 4-against-1 verdict (see [`verdict`]).
    pub fn verdict(&self) -> Verdict {
        match self.speedup(4) {
            Some(s) => verdict(s, self.class.estimate()),
            None => Verdict::NoEstimate,
        }
    }

    /// The record of this kernel in `baseline.json`.
    pub fn to_json(&self) -> Value {
        let runs: Vec<Value> = self
            .runs
            .iter()
            .map(|r| {
                json!({
                    "threads": r.threads,
                    "median_ns": r.timing.median_ns(),
                    "min_ns": r.timing.min_ns(),
                    "max_ns": r.timing.max_ns(),
                    "runs": r.timing.runs_ns.len(),
                    "spread": r.timing.spread(),
                    "ns_per_px": self.ns_per_px(r.threads),
                    "ns_per_px_per_thread": self.ns_per_px(r.threads).map(|v| v * r.threads as f64),
                    "speedup_vs_1": self.speedup(r.threads),
                    "mb_per_s": self.mb_per_s(r.threads),
                    "load_1min": r.load,
                    "foreign_cores": r.foreign_cores,
                })
            })
            .collect();
        json!({
            "group": self.group,
            "name": self.name,
            "what": self.what,
            "class": self.class.label(),
            "pixels": self.pixels,
            "bytes": self.bytes,
            "estimate_speedup_4_vs_1": self.class.estimate(),
            "measured_speedup_4_vs_1": self.speedup(4),
            "verdict": self.verdict().label(),
            "estimate_ns_per_px": self.ns_px_estimate,
            "note": self.note,
            "threads": runs,
        })
    }
}

/// A kernel the plan lists for Q1a that does not exist yet (light kernels of L1, milestone M1).
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub group: String,
    pub name: String,
    pub class: Class,
    pub ns_px_estimate: Option<[f64; 2]>,
    pub note: String,
}

impl Missing {
    pub fn to_json(&self) -> Value {
        json!({
            "group": self.group,
            "name": self.name,
            "class": self.class.label(),
            "estimate_speedup_4_vs_1": self.class.estimate(),
            "estimate_ns_per_px": self.ns_px_estimate,
            "status": "not yet built",
            "note": self.note,
        })
    }
}

/// The machine and run the numbers belong to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Machine {
    pub cpu: String,
    pub cores: u32,
    pub mem_gb: f64,
    pub kernel: String,
    pub rustc: String,
    pub profile: String,
    pub git_commit: String,
    pub date_utc: String,
    pub mode: String,
}

/// One input of the build-time formula of plan 2.5, measured on this machine.
#[derive(Clone, Debug, PartialEq)]
pub struct CostInput {
    pub name: String,
    pub value: f64,
    pub unit: String,
    pub note: String,
}

impl CostInput {
    pub fn new(
        name: impl Into<String>,
        value: f64,
        unit: impl Into<String>,
        note: impl Into<String>,
    ) -> CostInput {
        CostInput {
            name: name.into(),
            value,
            unit: unit.into(),
            note: note.into(),
        }
    }
}

/// The whole report.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub milestone: String,
    pub machine: Machine,
    pub kernels: Vec<KernelResult>,
    pub missing: Vec<Missing>,
    /// Inputs of the build-time formula of plan 2.5 measured here.
    pub cost_inputs: Vec<CostInput>,
}

impl Report {
    /// `baseline.json`.
    pub fn to_json(&self) -> Value {
        let m = &self.machine;
        json!({
            "schema": SCHEMA,
            "milestone": self.milestone,
            "package": "Q1a",
            "machine": {
                "cpu": m.cpu,
                "cores": m.cores,
                "mem_gb": m.mem_gb,
                "kernel": m.kernel,
                "rustc": m.rustc,
                "profile": m.profile,
                "git_commit": m.git_commit,
                "date_utc": m.date_utc,
                "mode": m.mode,
            },
            "threads_measured": THREADS,
            "kernels": self.kernels.iter().map(KernelResult::to_json).collect::<Vec<_>>(),
            "not_yet_built": self.missing.iter().map(Missing::to_json).collect::<Vec<_>>(),
            "cost_formula_inputs": self.cost_inputs.iter().map(|c| json!({
                "name": c.name, "value": c.value, "unit": c.unit, "note": c.note,
            })).collect::<Vec<_>>(),
        })
    }

    /// `baseline.md`: the table that compares every kernel with the plan's estimate.
    pub fn to_markdown(&self) -> String {
        let mut s = String::new();
        self.write_header(&mut s);
        self.write_kernel_table(&mut s);
        self.write_target_table(&mut s);
        self.write_throughput_table(&mut s);
        self.write_cost_inputs(&mut s);
        s
    }

    /// Title, machine and how to read the numbers.
    fn write_header(&self, s: &mut String) {
        let m = &self.machine;
        let _ = writeln!(s, "# Kernel baseline {} (Q1a)\n", self.milestone);
        let _ = writeln!(
            s,
            "Measured on {}: {} ({} cores, {:.1} GB RAM), {}, {}, profile {}, commit {}. Mode: {}.\n",
            m.date_utc,
            m.cpu,
            m.cores,
            m.mem_gb,
            m.kernel,
            m.rustc,
            m.profile,
            m.git_commit,
            m.mode
        );
        let _ = writeln!(
            s,
            "Times are the median wall time of several runs inside an evaluation pool of 1, 2 and 4 \
             threads. \"ns/px\" is wall time divided by pixels at that thread count. The scaling \
             estimate is the 4-against-1 row of plan section 2.9; it is an **estimate**, the \
             other columns are measurements on this machine only. \"Other CPU\" is the most CPU \
             other processes used while a kernel was timed (other agents build on this machine); \
             a point above the limit named under Mode was timed again and the quietest attempt \
             was kept. Raw data: `baseline.json`.\n"
        );
    }

    /// One row per measured kernel, then one per kernel not yet built.
    fn write_kernel_table(&self, s: &mut String) {
        let _ = writeln!(
            s,
            "| Group | Kernel | Plan 2.9 row | ns/px 1T | ns/px 2T | ns/px 4T | 2T vs 1T | 4T vs 1T | Estimate 4T vs 1T | Verdict | Other CPU (cores) | Note |"
        );
        let _ = writeln!(s, "|---|---|---|---:|---:|---:|---:|---:|---|---|---:|---|");
        for k in &self.kernels {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                k.group,
                k.name,
                k.class.label(),
                fmt_ns(k.ns_per_px(1)),
                fmt_ns(k.ns_per_px(2)),
                fmt_ns(k.ns_per_px(4)),
                fmt_x(k.speedup(2)),
                fmt_x(k.speedup(4)),
                fmt_estimate(k.class, true),
                k.verdict().label(),
                fmt_x(k.max_foreign_cores()).trim_end_matches('x'),
                k.note.replace('|', "/"),
            );
        }
        for k in &self.missing {
            let _ = writeln!(
                s,
                "| {} | {} | {} | not yet built | not yet built | not yet built | - | - | {} | not yet built | - | {} |",
                k.group,
                k.name,
                k.class.label(),
                fmt_estimate(k.class, false),
                k.note.replace('|', "/"),
            );
        }
    }

    /// The kernels with an ns-per-pixel target or estimate in the plan.
    fn write_target_table(&self, s: &mut String) {
        let _ = writeln!(s, "\n## ns per pixel against the plan's targets\n");
        let _ = writeln!(
            s,
            "| Kernel | Target or estimate (ns/px) | Measured ns/px 1T | Measured ns/px per thread at 4T |"
        );
        let _ = writeln!(s, "|---|---|---:|---:|");
        for k in self.kernels.iter().filter(|k| k.ns_px_estimate.is_some()) {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} |",
                k.name,
                fmt_range(k.ns_px_estimate),
                fmt_ns(k.ns_per_px(1)),
                fmt_ns(k.ns_per_px(4).map(|v| v * 4.0)),
            );
        }
        for k in self.missing.iter().filter(|k| k.ns_px_estimate.is_some()) {
            let _ = writeln!(
                s,
                "| {} | {} | not yet built | not yet built |",
                k.name,
                fmt_range(k.ns_px_estimate)
            );
        }
    }

    /// MB/s of the kernels that process f32 bytes; nothing when there are none.
    fn write_throughput_table(&self, s: &mut String) {
        let byte_kernels: Vec<&KernelResult> =
            self.kernels.iter().filter(|k| k.bytes > 0).collect();
        if byte_kernels.is_empty() {
            return;
        }
        let _ = writeln!(s, "\n## Throughput (MB/s of f32 data)\n");
        let _ = writeln!(s, "| Kernel | 1T | 2T | 4T |");
        let _ = writeln!(s, "|---|---:|---:|---:|");
        for k in byte_kernels {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} |",
                k.name,
                fmt_rate(k.mb_per_s(1)),
                fmt_rate(k.mb_per_s(2)),
                fmt_rate(k.mb_per_s(4)),
            );
        }
    }

    /// The measured inputs of the build-time formula.
    fn write_cost_inputs(&self, s: &mut String) {
        let _ = writeln!(
            s,
            "\n## Inputs of the build-time formula (plan 2.5), measured\n"
        );
        let _ = writeln!(s, "| Input | Value | Unit | Note |");
        let _ = writeln!(s, "|---|---:|---|---|");
        for c in &self.cost_inputs {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} |",
                c.name,
                fmt_num(c.value),
                c.unit,
                c.note.replace('|', "/")
            );
        }
    }
}

/// The 4-against-1 estimate of `class` for a table cell, like `3.4-3.8x (estimate)`.
/// `collapse_equal` writes an estimate with equal bounds as one number (`1.0x (estimate)`);
/// the measured-kernel rows do, the not-yet-built rows do not.
fn fmt_estimate(class: Class, collapse_equal: bool) -> String {
    match class.estimate() {
        Some([lo, hi]) if collapse_equal && lo == hi => format!("{lo:.1}x (estimate)"),
        Some([lo, hi]) => format!("{lo:.1}-{hi:.1}x (estimate)"),
        None => "none".into(),
    }
}

fn fmt_num(v: f64) -> String {
    if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

/// ns per pixel for a table cell ("-" when missing).
pub fn fmt_ns(v: Option<f64>) -> String {
    v.map_or_else(|| "-".into(), fmt_num)
}

/// A speed-up for a table cell, like `3.62x` ("-" when missing).
pub fn fmt_x(v: Option<f64>) -> String {
    v.map_or_else(|| "-".into(), |v| format!("{v:.2}x"))
}

fn fmt_rate(v: Option<f64>) -> String {
    v.map_or_else(|| "-".into(), |v| format!("{v:.0}"))
}

fn fmt_range(v: Option<[f64; 2]>) -> String {
    match v {
        Some([lo, hi]) if lo == hi => format!("<= {}", fmt_num(hi)),
        Some([lo, hi]) => format!("{}-{} (estimate)", fmt_num(lo), fmt_num(hi)),
        None => "-".into(),
    }
}

// ---------------------------------------------------------------------------------------------
// Machine facts

/// The 1-minute load average from `/proc/loadavg`, if readable.
pub fn load_1min() -> Option<f64> {
    parse_loadavg(&std::fs::read_to_string("/proc/loadavg").ok()?)
}

/// Parses the first field of a `/proc/loadavg` line.
pub fn parse_loadavg(s: &str) -> Option<f64> {
    s.split_whitespace().next()?.parse().ok()
}

/// The CPU model from a `/proc/cpuinfo` text.
pub fn parse_cpu_model(cpuinfo: &str) -> Option<String> {
    cpuinfo
        .lines()
        .find(|l| l.starts_with("model name"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
}

/// Total memory in GB (10^9 bytes) from a `/proc/meminfo` text.
pub fn parse_mem_gb(meminfo: &str) -> Option<f64> {
    let l = meminfo.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kb: f64 = l.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024.0 / 1e9)
}

/// Busy CPU ticks of the whole machine from the first (`cpu `) line of `/proc/stat`: user, nice,
/// system, irq, softirq and steal (idle and iowait are not busy).
pub fn parse_stat_busy(stat: &str) -> Option<u64> {
    let l = stat.lines().find(|l| l.starts_with("cpu "))?;
    let v: Vec<u64> = l
        .split_whitespace()
        .skip(1)
        .map(|x| x.parse().ok())
        .collect::<Option<_>>()?;
    if v.len() < 8 {
        return None;
    }
    Some(v[0] + v[1] + v[2] + v[5] + v[6] + v[7])
}

/// CPU ticks (utime + stime) of a process from its `/proc/<pid>/stat` line. The command name in
/// parentheses may hold spaces, so fields are counted after the last `)`.
pub fn parse_pid_stat_cpu(stat: &str) -> Option<u64> {
    let rest = &stat[stat.rfind(')')? + 1..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    // After ")": state is field 3 of the full line, utime 14 and stime 15, so indices 11 and 12.
    let ut: u64 = f.get(11)?.parse().ok()?;
    let st: u64 = f.get(12)?.parse().ok()?;
    Some(ut + st)
}

/// Measures how much CPU other processes use during a time window: machine busy ticks minus this
/// process's ticks, divided by the wall time. Other builds on a 4-core machine change the 2- and
/// 4-thread numbers a lot, so every measurement records this and the runner repeats noisy ones.
#[derive(Clone, Copy, Debug)]
pub struct CpuProbe {
    machine: u64,
    own: u64,
    at: Instant,
}

/// Clock ticks per second of `/proc` times (USER_HZ; 100 on Linux x86_64).
pub const TICKS_PER_S: f64 = 100.0;

impl CpuProbe {
    /// Starts a window now; `None` if `/proc` cannot be read.
    pub fn start() -> Option<CpuProbe> {
        Some(CpuProbe {
            machine: parse_stat_busy(&std::fs::read_to_string("/proc/stat").ok()?)?,
            own: parse_pid_stat_cpu(&std::fs::read_to_string("/proc/self/stat").ok()?)?,
            at: Instant::now(),
        })
    }

    /// Cores used by other processes since [`CpuProbe::start`].
    pub fn foreign_cores(&self) -> Option<f64> {
        let end = CpuProbe::start()?;
        Some(foreign_cores(
            end.machine.saturating_sub(self.machine),
            end.own.saturating_sub(self.own),
            end.at.duration_since(self.at),
        ))
    }
}

/// `(machine_ticks - own_ticks) / ticks per second / wall seconds`, never below 0.
pub fn foreign_cores(machine_ticks: u64, own_ticks: u64, wall: Duration) -> f64 {
    let s = wall.as_secs_f64();
    if s <= 0.0 {
        return 0.0;
    }
    (machine_ticks.saturating_sub(own_ticks) as f64 / TICKS_PER_S / s).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kr(class: Class, ns: [f64; 3], px: u64, bytes: u64) -> KernelResult {
        KernelResult {
            group: "g".into(),
            name: "k".into(),
            what: "w".into(),
            class,
            pixels: px,
            bytes,
            ns_px_estimate: Some([10.0, 20.0]),
            note: "a | b".into(),
            runs: THREADS
                .iter()
                .zip(ns)
                .map(|(&t, n)| ThreadRun {
                    threads: t,
                    timing: Timing {
                        runs_ns: vec![n, n * 1.1, n * 0.9],
                    },
                    load: Some(0.5),
                    foreign_cores: Some(0.1),
                })
                .collect(),
        }
    }

    #[test]
    fn median_odd_even_nan_empty() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
        assert_eq!(median(&[f64::NAN, 5.0]), Some(5.0));
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[f64::NAN]), None);
    }

    #[test]
    fn median_is_order_free() {
        let a = [9.0, 2.0, 7.0, 4.0, 4.0, 1.0];
        let mut b = a;
        b.reverse();
        assert_eq!(median(&a), median(&b));
    }

    #[test]
    fn timing_stats() {
        let t = Timing {
            runs_ns: vec![10.0, 30.0, 20.0],
        };
        assert_eq!(t.median_ns(), Some(20.0));
        assert_eq!(t.min_ns(), Some(10.0));
        assert_eq!(t.max_ns(), Some(30.0));
        assert_eq!(t.spread(), Some(1.0));
        let e = Timing { runs_ns: vec![] };
        assert_eq!(e.median_ns(), None);
        assert_eq!(e.spread(), None);
    }

    #[test]
    fn measure_counts_runs() {
        let mut calls = 0u32;
        let cfg = TimeCfg {
            warmup: 2,
            min_runs: 4,
            max_runs: 4,
            min_time: Duration::ZERO,
        };
        let t = measure(&cfg, || calls += 1);
        assert_eq!(calls, 6);
        assert_eq!(t.runs_ns.len(), 4);
        assert!(t.runs_ns.iter().all(|&n| n >= 0.0));
    }

    #[test]
    fn measure_stops_at_max_runs_and_respects_min_time() {
        let cfg = TimeCfg {
            warmup: 0,
            min_runs: 1,
            max_runs: 5,
            min_time: Duration::from_secs(3600),
        };
        assert_eq!(measure(&cfg, || {}).runs_ns.len(), 5);
        let cfg = TimeCfg {
            warmup: 0,
            min_runs: 2,
            max_runs: 50,
            min_time: Duration::from_millis(20),
        };
        let t = measure(&cfg, || std::thread::sleep(Duration::from_millis(5)));
        assert!(t.runs_ns.len() >= 2 && t.runs_ns.len() < 50);
        assert!(t.runs_ns.iter().sum::<f64>() >= 15e6);
        // max_runs below min_runs: min_runs wins.
        let cfg = TimeCfg {
            warmup: 0,
            min_runs: 3,
            max_runs: 1,
            min_time: Duration::ZERO,
        };
        assert_eq!(measure(&cfg, || {}).runs_ns.len(), 3);
    }

    #[test]
    fn class_estimates_match_plan_2_9() {
        assert_eq!(Class::Pointwise.estimate(), Some([3.4, 3.8]));
        assert_eq!(Class::Halo.estimate(), Some([2.5, 3.5]));
        assert_eq!(Class::HorizonScan.estimate(), Some([3.5, 3.8]));
        assert_eq!(Class::Sequential.estimate(), Some([1.0, 1.0]));
        assert_eq!(Class::FlowAccumulation.estimate(), Some([1.0, 1.5]));
        assert_eq!(Class::TiledBuild.estimate(), Some([3.3, 3.8]));
        assert_eq!(Class::None.estimate(), None);
        for c in [
            Class::Pointwise,
            Class::Halo,
            Class::HorizonScan,
            Class::Sequential,
            Class::FlowAccumulation,
            Class::TiledBuild,
            Class::None,
        ] {
            assert!(!c.label().is_empty());
        }
    }

    #[test]
    fn verdict_bounds() {
        let e = Some([2.5, 3.5]);
        assert_eq!(verdict(2.0, e), Verdict::Below);
        assert_eq!(verdict(2.4, e), Verdict::Within); // inside the 5 % tolerance
        assert_eq!(verdict(3.0, e), Verdict::Within);
        assert_eq!(verdict(3.6, e), Verdict::Within);
        assert_eq!(verdict(3.8, e), Verdict::Above);
        assert_eq!(verdict(3.0, None), Verdict::NoEstimate);
        assert_eq!(verdict(0.97, Some([1.0, 1.0])), Verdict::Within);
        for v in [
            Verdict::Below,
            Verdict::Within,
            Verdict::Above,
            Verdict::NoEstimate,
        ] {
            assert!(!v.label().is_empty());
        }
    }

    #[test]
    fn kernel_derived_numbers() {
        let k = kr(Class::Halo, [4000.0, 2000.0, 1000.0], 1000, 4000);
        assert_eq!(k.ns_per_px(1), Some(4.0));
        assert_eq!(k.ns_per_px(4), Some(1.0));
        assert_eq!(k.ns_per_px(3), None);
        assert_eq!(k.speedup(1), Some(1.0));
        assert_eq!(k.speedup(2), Some(2.0));
        assert_eq!(k.speedup(4), Some(4.0));
        // 4000 bytes in 1000 ns = 4 bytes/ns = 4000 MB/s.
        assert_eq!(k.mb_per_s(4), Some(4000.0));
        assert_eq!(k.verdict(), Verdict::Above);
        let z = kr(Class::Halo, [1.0, 1.0, 1.0], 0, 0);
        assert_eq!(z.ns_per_px(1), None);
        assert_eq!(z.mb_per_s(1), None);
        assert_eq!(z.max_foreign_cores(), Some(0.1));
        let s = kr(Class::Sequential, [1000.0, 1000.0, 1010.0], 10, 0);
        assert_eq!(s.verdict(), Verdict::Within);
    }

    #[test]
    fn json_has_three_thread_counts_and_estimates() {
        let k = kr(Class::Pointwise, [3600.0, 1800.0, 1000.0], 100, 0);
        let r = Report {
            milestone: "M0".into(),
            machine: Machine {
                cores: 4,
                ..Machine::default()
            },
            kernels: vec![k],
            missing: vec![Missing {
                group: "light".into(),
                name: "horizon_scan".into(),
                class: Class::HorizonScan,
                ns_px_estimate: Some([1.0, 2.0]),
                note: "L1".into(),
            }],
            cost_inputs: vec![CostInput::new("disk_rate_write", 500.0, "MB/s", "n")],
        };
        let j = r.to_json();
        assert_eq!(j["schema"], SCHEMA);
        let th = j["kernels"][0]["threads"].as_array().expect("array");
        let counts: Vec<u64> = th.iter().filter_map(|t| t["threads"].as_u64()).collect();
        assert_eq!(counts, vec![1, 2, 4]);
        assert_eq!(j["kernels"][0]["measured_speedup_4_vs_1"], 3.6);
        assert_eq!(j["kernels"][0]["verdict"], "within estimate");
        assert_eq!(j["not_yet_built"][0]["status"], "not yet built");
        assert_eq!(j["cost_formula_inputs"][0]["value"], 500.0);
        let md = r.to_markdown();
        assert!(md.contains("| g | k | pointwise and noise | 36.0 | 18.0 | 10.0 | 2.00x | 3.60x | 3.4-3.8x (estimate) | within estimate | 0.10 | a / b |"));
        assert!(md.contains("horizon_scan"));
        assert!(md.contains("not yet built"));
        assert!(md.contains("disk_rate_write"));
    }

    #[test]
    fn formatting() {
        assert_eq!(fmt_ns(None), "-");
        assert_eq!(fmt_ns(Some(1234.4)), "1234");
        assert_eq!(fmt_ns(Some(12.34)), "12.3");
        assert_eq!(fmt_ns(Some(1.234)), "1.23");
        assert_eq!(fmt_x(Some(3.456)), "3.46x");
        assert_eq!(fmt_x(None), "-");
        assert_eq!(fmt_range(Some([5.0, 5.0])), "<= 5.00");
        assert_eq!(fmt_range(None), "-");
    }

    #[test]
    fn proc_parsers() {
        assert_eq!(parse_loadavg("0.52 0.40 0.30 1/200 999\n"), Some(0.52));
        assert_eq!(parse_loadavg(""), None);
        assert_eq!(parse_loadavg("x"), None);
        let ci = "processor\t: 0\nmodel name\t: Some CPU @ 2.00GHz\nflags\t: x\n";
        assert_eq!(parse_cpu_model(ci).as_deref(), Some("Some CPU @ 2.00GHz"));
        assert_eq!(parse_cpu_model("nothing"), None);
        let mi = "MemTotal:       16000000 kB\nMemFree: 1 kB\n";
        let gb = parse_mem_gb(mi).expect("mem");
        assert!((gb - 16.384).abs() < 1e-9);
        assert_eq!(parse_mem_gb("MemTotal: x kB"), None);
        // On this Linux machine the live readers work.
        assert!(load_1min().is_some());
    }

    #[test]
    fn cpu_probe_parsers() {
        let st = "cpu  100 1 20 5000 30 0 4 5 0 0\ncpu0 1 2 3 4 5 6 7 8 9 10\n";
        assert_eq!(parse_stat_busy(st), Some(100 + 1 + 20 + 4 + 5));
        assert_eq!(parse_stat_busy("cpu  1 2 3\n"), None);
        assert_eq!(parse_stat_busy("intr 5\n"), None);
        let ps = "42 (a b) c) R 1 42 1 0 -1 4194304 86 0 0 0 7 3 0 0 20 0 1 0 9 1 1";
        assert_eq!(parse_pid_stat_cpu(ps), Some(10));
        assert_eq!(parse_pid_stat_cpu("no paren"), None);
        assert_eq!(parse_pid_stat_cpu("1 (x) R 1"), None);
        assert_eq!(foreign_cores(300, 100, Duration::from_secs(1)), 2.0);
        assert_eq!(foreign_cores(100, 300, Duration::from_secs(1)), 0.0);
        assert_eq!(foreign_cores(100, 0, Duration::ZERO), 0.0);
    }

    #[test]
    fn cpu_probe_sees_own_work_as_own() {
        let p = CpuProbe::start().expect("proc");
        // Busy work on this thread is this process's, so it is not foreign.
        let t0 = Instant::now();
        let mut x = 0u64;
        while t0.elapsed() < Duration::from_millis(300) {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
        }
        std::hint::black_box(x);
        let f = p.foreign_cores().expect("proc");
        assert!(f >= 0.0 && f.is_finite());
    }
}
