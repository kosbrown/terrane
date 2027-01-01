//! Resident memory of the app and its build child (A9 definition of done: app plus
//! child stay under the budget).
//!
//! The kernel's `VmRSS` line of `/proc/<pid>/status` is read; this is a read of kernel
//! memory, not of the disk, so the UI thread may do it a few times a second.

use serde_json::{Value, json};

/// The resident memory of a process in bytes: `pid` is a number or `"self"`.
pub fn rss_of(pid: &str) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    parse_vm_rss(&text)
}

/// The memory of a process that the system moved out (swap), in bytes.
pub fn swap_of(pid: &str) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    parse_line(&text, "VmSwap:")
}

/// `VmRSS` of a `/proc/<pid>/status` text in bytes.
pub fn parse_vm_rss(status: &str) -> Option<u64> {
    parse_line(status, "VmRSS:")
}

fn parse_line(status: &str, name: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with(name))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kib.checked_mul(1024)
}

/// The largest samples of one build.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RssPeaks {
    /// The shared budget of app and child in bytes.
    pub budget: u64,
    pub app: u64,
    pub child: u64,
    /// Largest sum of one sample (app and child at the same moment).
    pub sum: u64,
    pub samples: u64,
}

impl RssPeaks {
    /// No samples yet, for a shared budget of `budget` bytes.
    pub fn new(budget: u64) -> Self {
        Self {
            budget,
            ..Self::default()
        }
    }

    /// Add one sample (a missing value counts as 0: the child has not started or has ended).
    pub fn sample(&mut self, app: Option<u64>, child: Option<u64>) {
        let (app, child) = (app.unwrap_or(0), child.unwrap_or(0));
        self.app = self.app.max(app);
        self.child = self.child.max(child);
        self.sum = self.sum.max(app + child);
        self.samples += 1;
    }

    /// Whether every sample stayed under the budget.
    pub fn under_budget(&self) -> bool {
        self.sum <= self.budget
    }

    pub fn to_json(&self) -> Value {
        json!({
            "app_peak": self.app,
            "child_peak": self.child,
            "sum_peak": self.sum,
            "budget": self.budget,
            "samples": self.samples,
            "under_budget": self.under_budget(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vm_rss_is_read_in_bytes() {
        let s = "Name:\tterrane\nVmPeak:\t  9000 kB\nVmRSS:\t  2048 kB\n";
        assert_eq!(parse_vm_rss(s), Some(2 << 20));
        assert_eq!(parse_vm_rss("Name: x\n"), None);
        assert!(rss_of("self").is_some_and(|b| b > 0));
        assert_eq!(rss_of("not-a-pid"), None);
    }

    #[test]
    fn peaks_track_the_largest_sum_of_one_sample() {
        let mut p = RssPeaks::new(100);
        p.sample(Some(60), Some(10));
        p.sample(Some(20), Some(50));
        p.sample(None, None);
        assert_eq!((p.app, p.child, p.sum, p.samples), (60, 50, 70, 3));
        assert!(p.under_budget());
        p.sample(Some(60), Some(50));
        assert!(!p.under_budget());
    }
}
