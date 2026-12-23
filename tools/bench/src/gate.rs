//! Q1b: the 25 % performance regression gate (plan section 9 "Performance").
//!
//! The gate compares a fresh kernel report with a stored one from the same machine (both in the
//! layout of `baseline.json`, [`crate::Report::to_json`]). For every kernel present in both it
//! takes the ratio `current ns/px / baseline ns/px` at each thread count measured in both, and
//! the **median** of those ratios is the kernel's slow-down. A kernel whose slow-down is above
//! `1 + tolerance` fails the gate. The median over 1, 2 and 4 threads keeps one disturbed point
//! (other agents build on the dev machine) from failing the gate alone, while a kernel that is
//! really slower is slower at every thread count.
//!
//! The gate is only meaningful against a baseline of the same machine; the report names the
//! machine of both sides so a reader can check that.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Allowed slow-down of a kernel before the gate fails: 25 % (plan section 9 "Performance").
pub const GATE_TOLERANCE: f64 = 0.25;

/// ns/px per thread count of every kernel of one report, by kernel name.
pub type KernelTimes = BTreeMap<String, BTreeMap<u32, f64>>;

/// The result of one kernel in the gate.
#[derive(Clone, Debug, PartialEq)]
pub struct KernelCheck {
    pub name: String,
    /// `(threads, current / baseline)` for every thread count measured on both sides.
    pub ratios: Vec<(u32, f64)>,
    /// Median of the ratios: the kernel's slow-down (1.0 = unchanged).
    pub slowdown: f64,
    pub regressed: bool,
}

/// The result of the whole gate.
#[derive(Clone, Debug, PartialEq)]
pub struct GateReport {
    pub tolerance: f64,
    pub checks: Vec<KernelCheck>,
    /// Kernels of the current report that the baseline does not have (not gated).
    pub new_kernels: Vec<String>,
    pub baseline_machine: Value,
    pub current_machine: Value,
}

impl GateReport {
    /// True when no kernel slowed down by more than the tolerance.
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| !c.regressed)
    }

    /// The kernels that failed.
    pub fn regressions(&self) -> impl Iterator<Item = &KernelCheck> {
        self.checks.iter().filter(|c| c.regressed)
    }

    /// `gate.json`.
    pub fn to_json(&self) -> Value {
        json!({
            "tolerance": self.tolerance,
            "passed": self.passed(),
            "baseline_machine": self.baseline_machine,
            "current_machine": self.current_machine,
            "kernels": self.checks.iter().map(|c| json!({
                "name": c.name,
                "slowdown": c.slowdown,
                "regressed": c.regressed,
                "ratios": c.ratios.iter().map(|(t, r)| json!({"threads": t, "ratio": r}))
                    .collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "not_in_baseline": self.new_kernels,
        })
    }

    /// `gate.md`: one line per kernel, failures first.
    pub fn to_markdown(&self) -> String {
        let mut s = String::new();
        let verdict = if self.passed() { "passed" } else { "FAILED" };
        let _ = writeln!(
            s,
            "# Regression gate ({verdict})\n\nA kernel fails when the median over its thread \
             counts of `current ns/px / baseline ns/px` is above {:.2} (a slow-down of more \
             than {:.0} %). Measured on the machine of the current report.\n",
            1.0 + self.tolerance,
            self.tolerance * 100.0
        );
        s.push_str("| Kernel | Slow-down (median) | Ratios per thread count | Result |\n");
        s.push_str("|---|---:|---|---|\n");
        let mut rows: Vec<&KernelCheck> = self.checks.iter().collect();
        rows.sort_by_key(|c| !c.regressed);
        for c in rows {
            let ratios: Vec<String> = c
                .ratios
                .iter()
                .map(|(t, r)| format!("{t}T {r:.2}"))
                .collect();
            let result = if c.regressed { "regression" } else { "ok" };
            let _ = writeln!(
                s,
                "| {} | {:.2}x | {} | {result} |",
                c.name,
                c.slowdown,
                ratios.join(", ")
            );
        }
        if !self.new_kernels.is_empty() {
            let _ = writeln!(
                s,
                "\nNot in the baseline (not gated): {}",
                self.new_kernels.join(", ")
            );
        }
        s
    }
}

/// Reads the ns/px per thread count of every kernel of a report in the `baseline.json` layout.
/// Points without a number (a failed timing) are left out.
pub fn kernel_times(report: &Value) -> KernelTimes {
    let mut out = KernelTimes::new();
    let Some(kernels) = report.get("kernels").and_then(Value::as_array) else {
        return out;
    };
    for k in kernels {
        let Some(name) = k.get("name").and_then(Value::as_str) else {
            continue;
        };
        let points = out.entry(name.to_string()).or_default();
        for t in k
            .get("threads")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let threads = t.get("threads").and_then(Value::as_u64);
            let ns = t.get("ns_per_px").and_then(Value::as_f64);
            if let (Some(threads), Some(ns)) = (threads, ns)
                && ns > 0.0
            {
                points.insert(threads as u32, ns);
            }
        }
    }
    out
}

/// Runs the gate: `current` against `baseline`, both reports in the `baseline.json` layout.
pub fn check(current: &Value, baseline: &Value, tolerance: f64) -> GateReport {
    let base = kernel_times(baseline);
    let mut checks = Vec::new();
    let mut new_kernels = Vec::new();
    for (name, points) in kernel_times(current) {
        match base.get(&name) {
            Some(b) => {
                if let Some(c) = check_kernel(&name, &points, b, tolerance) {
                    checks.push(c);
                }
            }
            None => new_kernels.push(name),
        }
    }
    GateReport {
        tolerance,
        checks,
        new_kernels,
        baseline_machine: baseline.get("machine").cloned().unwrap_or(Value::Null),
        current_machine: current.get("machine").cloned().unwrap_or(Value::Null),
    }
}

/// One kernel: the ratios at the thread counts both sides measured, and their median.
fn check_kernel(
    name: &str,
    current: &BTreeMap<u32, f64>,
    baseline: &BTreeMap<u32, f64>,
    tolerance: f64,
) -> Option<KernelCheck> {
    let ratios: Vec<(u32, f64)> = current
        .iter()
        .filter_map(|(t, c)| baseline.get(t).map(|b| (*t, c / b)))
        .collect();
    let values: Vec<f64> = ratios.iter().map(|(_, r)| *r).collect();
    let slowdown = crate::median(&values)?;
    Some(KernelCheck {
        name: name.to_string(),
        ratios,
        slowdown,
        regressed: slowdown > 1.0 + tolerance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(kernels: &[(&str, &[(u32, f64)])]) -> Value {
        json!({
            "machine": {"cpu": "test"},
            "kernels": kernels.iter().map(|(n, pts)| json!({
                "name": n,
                "threads": pts.iter().map(|(t, ns)| json!({"threads": t, "ns_per_px": ns}))
                    .collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn unchanged_kernels_pass() {
        let b = report(&[("blur", &[(1, 10.0), (2, 5.0), (4, 3.0)])]);
        let g = check(&b, &b, GATE_TOLERANCE);
        assert!(g.passed());
        assert_eq!(g.checks[0].slowdown, 1.0);
    }

    #[test]
    fn a_kernel_slowed_by_half_fails() {
        let b = report(&[
            ("blur", &[(1, 10.0), (2, 5.0), (4, 3.0)]),
            ("noise", &[(1, 100.0), (4, 25.0)]),
        ]);
        let c = report(&[
            ("blur", &[(1, 15.0), (2, 7.5), (4, 4.5)]),
            ("noise", &[(1, 101.0), (4, 25.0)]),
        ]);
        let g = check(&c, &b, GATE_TOLERANCE);
        assert!(!g.passed());
        let names: Vec<&str> = g.regressions().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["blur"]);
        assert!(g.to_markdown().contains("FAILED"));
        assert_eq!(g.to_json()["passed"], json!(false));
    }

    #[test]
    fn one_disturbed_thread_count_does_not_fail_alone() {
        let b = report(&[("blur", &[(1, 10.0), (2, 5.0), (4, 3.0)])]);
        let c = report(&[("blur", &[(1, 10.0), (2, 5.0), (4, 6.0)])]);
        assert!(check(&c, &b, GATE_TOLERANCE).passed());
    }

    #[test]
    fn slow_down_just_inside_the_tolerance_passes() {
        let b = report(&[("k", &[(1, 100.0)])]);
        let c = report(&[("k", &[(1, 124.0)])]);
        assert!(check(&c, &b, GATE_TOLERANCE).passed());
        let c = report(&[("k", &[(1, 126.0)])]);
        assert!(!check(&c, &b, GATE_TOLERANCE).passed());
    }

    #[test]
    fn kernels_missing_from_the_baseline_are_listed_not_gated() {
        let b = report(&[("old", &[(1, 1.0)])]);
        let c = report(&[("old", &[(1, 1.0)]), ("new", &[(1, 9.0)])]);
        let g = check(&c, &b, GATE_TOLERANCE);
        assert!(g.passed());
        assert_eq!(g.new_kernels, ["new"]);
    }

    #[test]
    fn malformed_reports_give_no_points() {
        assert!(kernel_times(&json!({})).is_empty());
        let g = check(&json!({"kernels": 3}), &json!(null), GATE_TOLERANCE);
        assert!(g.passed() && g.checks.is_empty());
    }
}
