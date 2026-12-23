//! `terrane gpu selftest`: every attached kernel against its CPU node on the chosen adapter.
//!
//! GP2's probe (256 px at an odd world offset, deterministic inputs, strict GPU attempt,
//! compared with each output's tolerance) runs for every kernel now; stored results are not
//! reused, and the new ones are stored for the app and for builds. A kernel that fails runs on
//! the CPU; that is a result, not an error of the command (exit 0).

use super::SelftestArgs;
use super::open::{fresh_selftest, open_gpu};
use super::report::SelftestRow;
use crate::{CliError, registry};
use serde_json::json;
use terrane_core::gpu::types::GpuExecutor;

/// Runs `terrane gpu selftest` and returns the text (or JSON) to print.
pub fn run(a: &SelftestArgs) -> Result<String, CliError> {
    let nodes = registry();
    let gpu = open_gpu(&a.flags, &nodes, None)?;
    let report = fresh_selftest(&gpu, &nodes);
    let rows: Vec<SelftestRow> = report.results.iter().map(SelftestRow::of).collect();
    let caps = gpu.exec.caps();
    if a.json {
        let v = json!({
            "adapter": caps.adapter_name,
            "kind": caps.kind,
            "driver": format!("{} {}", caps.driver, caps.driver_info),
            "store": gpu.store.as_ref().map(|s| s.path(&report.key).display().to_string()),
            "kernels": rows,
        });
        return Ok(format!("{v}\n"));
    }
    let mut s = format!(
        "self-test on {} ({:?}, {} {})\n",
        caps.adapter_name, caps.kind, caps.driver, caps.driver_info
    );
    s.push_str(&table(&rows));
    let failed = rows.iter().filter(|r| r.failed()).count();
    s.push_str(&format!(
        "{} kernels, {failed} failed (a failed kernel runs on the CPU)\n",
        rows.len()
    ));
    Ok(s)
}

/// One line per kernel: key, outcome, largest difference, RMS and the detail.
pub fn table(rows: &[SelftestRow]) -> String {
    let mut s = String::new();
    for r in rows {
        s.push_str(&format!(
            "  {:<32} {:<10} max {:.3e} rms {:.3e}{}\n",
            r.key,
            r.outcome,
            r.max_abs,
            r.rms,
            if r.detail.is_empty() {
                String::new()
            } else {
                format!("  ({})", r.detail)
            }
        ));
    }
    s
}
