//! `terrane gpu info`: what the GPU runtime would use on this machine, without opening a device.
//!
//! Lists every Vulkan adapter, then for the adapter the choice picks (Auto ranks discrete,
//! integrated, virtual, other, software; `--gpu-adapter` overrides): the capability record
//! (limits), the memory heaps (GP1b), the adapter's features, what keeps the runtime from using
//! it, the GPU memory budget and what the GPU store holds for this adapter and driver. A machine
//! without an adapter gets a clear sentence and exit code 0.

use super::open::adapter_choice;
use super::{AdapterFlags, InfoArgs};
use serde::Serialize;
use std::panic::{AssertUnwindSafe, catch_unwind};
use terrane_core::gpu::types::{AdapterKind, GpuCaps, SelfTest};
use terrane_gpu::adapter::{self, AdapterEntry};
use terrane_gpu::executor::{auto_budget, clamp_budget};
use terrane_gpu::heap::HeapQuery;
use terrane_gpu::store::{AdapterKey, GpuStore};

/// Bytes in a mebibyte, for text output.
const MIB: u64 = 1 << 20;

/// The whole answer of `terrane gpu info`.
#[derive(Debug, Serialize)]
pub struct InfoReport {
    pub adapters: Vec<AdapterEntry>,
    /// The adapter the choice picks; `None` when none is usable.
    pub chosen: Option<ChosenAdapter>,
    /// Why no adapter is chosen, in a sentence.
    pub message: Option<String>,
}

/// The chosen adapter in detail.
#[derive(Debug, Serialize)]
pub struct ChosenAdapter {
    pub index: usize,
    pub caps: GpuCaps,
    /// One line on the memory heaps (GP1b's description).
    pub heaps: String,
    /// The adapter's wgpu features, in `SCREAMING_SNAKE_CASE`.
    pub features: Vec<String>,
    /// What keeps the runtime from using this adapter (empty: it can be used).
    pub problems: Vec<String>,
    pub budget_bytes: u64,
    /// `auto` or `--gpu-mem`.
    pub budget_source: &'static str,
    pub store: StoreState,
}

/// What the GPU store holds for an adapter and driver.
#[derive(Debug, Default, Serialize)]
pub struct StoreState {
    /// The record file; `None` when no store folder is known (no `HOME`).
    pub file: Option<String>,
    pub selftests_passed: usize,
    pub selftests_failed: usize,
    pub calibration: bool,
    /// The stored calibration came from a software adapter (not a speed measurement).
    pub calibration_software: bool,
    /// Path of the stored `terrane gpu bench` report (the benchmark mark).
    pub bench_report: Option<String>,
    /// A benchmark is stored, but an older GPU runtime measured it: it is not used.
    pub outdated_bench: bool,
    /// The record could not be read.
    pub error: Option<String>,
}

/// Runs `terrane gpu info`: text, or one JSON object with `--json`.
pub fn run(a: &InfoArgs) -> String {
    let report = gather(&a.flags);
    if a.json {
        let v = serde_json::to_value(&report)
            .unwrap_or_else(|e| serde_json::json!({"error": e.to_string()}));
        format!("{v}\n")
    } else {
        text(&report)
    }
}

/// Enumerates the adapters and describes the chosen one.
pub fn gather(flags: &AdapterFlags) -> InfoReport {
    let choice = match adapter_choice(flags) {
        Ok(c) => c,
        Err(e) => return no_adapter(Vec::new(), e.to_string()),
    };
    // A broken Vulkan loader may panic inside wgpu; that is "no adapter", not a crash.
    let listed = catch_unwind(AssertUnwindSafe(
        || adapter::enumerate(&adapter::instance()),
    ))
    .unwrap_or_default();
    let entries: Vec<AdapterEntry> = listed.iter().map(|(_, e)| e.clone()).collect();
    let picked = match adapter::pick(&entries, &choice) {
        Ok(i) => i,
        Err(why) => return no_adapter(entries, why.to_string()),
    };
    let (wgpu_adapter, entry) = &listed[picked];
    let mut caps = terrane_gpu::caps::caps_of(wgpu_adapter, choice.allow_software);
    let heap = terrane_gpu::heap::query(wgpu_adapter);
    terrane_gpu::heap::fill_caps(&mut caps, &heap);
    let features = wgpu_adapter
        .features()
        .iter_names()
        .map(|(name, _)| name.to_string())
        .collect();
    let chosen = ChosenAdapter {
        index: entry.index,
        problems: terrane_gpu::caps::problems(&caps),
        heaps: super::open::heaps_text(&heap.describe()),
        features,
        budget_bytes: budget(flags, &heap),
        budget_source: if flags.gpu_mem.is_some() {
            "--gpu-mem"
        } else {
            "auto"
        },
        store: store_state(GpuStore::from_env().as_ref(), &caps),
        caps,
    };
    InfoReport {
        adapters: entries,
        chosen: Some(chosen),
        message: None,
    }
}

fn no_adapter(adapters: Vec<AdapterEntry>, why: String) -> InfoReport {
    let software_hint = if adapters.iter().any(|e| e.kind == AdapterKind::Software) {
        " A software adapter can be used for tests with --gpu-allow-software; it is never a \
         speed measurement."
    } else {
        ""
    };
    InfoReport {
        adapters,
        chosen: None,
        message: Some(format!(
            "No usable GPU: {why}. Terrane runs everything on the CPU; GPU builds and the GPU \
             benchmark need a Vulkan driver for the graphics card.{software_hint}"
        )),
    }
}

/// The GPU memory budget the runtime would use: `--gpu-mem` clamped, else the Auto rule.
fn budget(flags: &AdapterFlags, heap: &HeapQuery) -> u64 {
    flags
        .gpu_mem
        .map(clamp_budget)
        .unwrap_or_else(|| auto_budget(heap.largest_device_local()))
}

/// What the store holds for the adapter and driver of `caps`.
pub fn store_state(store: Option<&GpuStore>, caps: &GpuCaps) -> StoreState {
    let Some(store) = store else {
        return StoreState::default();
    };
    let key = AdapterKey::of(caps);
    let (rec, error) = store.load_or_empty(&key);
    let count = |s: SelfTest| rec.selftests.values().filter(|r| r.state == s).count();
    StoreState {
        file: Some(store.path(&key).display().to_string()),
        selftests_passed: count(SelfTest::Passed),
        selftests_failed: count(SelfTest::Failed),
        calibration: rec.calibration.is_some(),
        calibration_software: rec.calibration.as_ref().is_some_and(|c| c.software),
        bench_report: rec.bench_report.clone(),
        outdated_bench: rec.outdated_bench,
        error: error.map(|e| e.to_string()),
    }
}

/// The text form: one `key value` line per fact, adapters indented.
pub fn text(r: &InfoReport) -> String {
    let mut s = format!("adapters      {}\n", r.adapters.len());
    for e in &r.adapters {
        s.push_str(&format!("  {}\n", adapter_line(e)));
    }
    match (&r.chosen, &r.message) {
        (Some(c), _) => s.push_str(&chosen_text(c)),
        (None, Some(m)) => s.push_str(&format!("chosen        none\n{m}\n")),
        (None, None) => s.push_str("chosen        none\n"),
    }
    s
}

fn adapter_line(e: &AdapterEntry) -> String {
    let note = if e.kind == AdapterKind::Software {
        " (software: only with --gpu-allow-software, never a speed measurement)"
    } else {
        ""
    };
    format!(
        "#{} {} ({:?}, vendor {:#06x}, device {:#06x}, driver {} {}){note}",
        e.index, e.name, e.kind, e.vendor, e.device, e.driver, e.driver_info
    )
}

fn chosen_text(c: &ChosenAdapter) -> String {
    let caps = &c.caps;
    let [wx, wy, wz] = caps.max_compute_workgroup_size;
    let yes_no = |b: bool| if b { "yes" } else { "no" };
    let problems = if c.problems.is_empty() {
        "none".to_string()
    } else {
        c.problems.join("; ")
    };
    let st = &c.store;
    let calibration = match (st.calibration, st.calibration_software) {
        (false, _) => "none",
        (true, true) => "stored (software adapter: not a speed measurement)",
        (true, false) => "stored",
    };
    let bench = match &st.bench_report {
        Some(path) => path.as_str(),
        None if st.outdated_bench => {
            "from an older version, not used (run `terrane gpu bench` again)"
        }
        None => "none (run `terrane gpu bench`)",
    };
    format!(
        "chosen        #{} {} ({:?})\n\
         driver        {} {}\n\
         limits        storage binding {} MiB, buffer {} MiB, {} storage buffers per stage, \
         workgroup {wx} x {wy} x {wz} ({} invocations), {} workgroups per dimension, \
         texture {} px\n\
         storage       r32float {}, timestamps {}\n\
         heaps         {}\n\
         features      {}\n\
         problems      {problems}\n\
         budget        {} MiB ({})\n\
         store         {}\n\
         self-tests    {} passed, {} failed\n\
         calibration   {calibration}\n\
         benchmark     {bench}\n",
        c.index,
        caps.adapter_name,
        caps.kind,
        caps.driver,
        caps.driver_info,
        caps.max_storage_buffer_binding_size / MIB,
        caps.max_buffer_size / MIB,
        caps.max_storage_buffers_per_shader_stage,
        caps.max_compute_invocations_per_workgroup,
        caps.max_compute_workgroups_per_dimension,
        caps.max_texture_dimension_2d,
        yes_no(caps.r32float_storage),
        yes_no(caps.timestamp_query),
        c.heaps,
        c.features.join(", "),
        c.budget_bytes / MIB,
        c.budget_source,
        st.file.as_deref().unwrap_or("none (no cache folder)"),
        st.selftests_passed,
        st.selftests_failed,
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn entry(kind: AdapterKind) -> AdapterEntry {
        AdapterEntry {
            index: 0,
            name: "Test GPU".into(),
            kind,
            vendor: 0x10de,
            device: 0x2684,
            driver: "drv".into(),
            driver_info: "1.0".into(),
        }
    }

    #[test]
    fn no_adapter_text_says_why_and_that_the_cpu_is_used() {
        let r = no_adapter(Vec::new(), "no Vulkan adapter".into());
        let t = text(&r);
        assert!(t.starts_with("adapters      0\n"));
        assert!(t.contains("chosen        none"));
        assert!(t.contains("No usable GPU: no Vulkan adapter."));
        assert!(t.contains("on the CPU"));
    }

    #[test]
    fn software_adapters_are_marked_in_the_list() {
        let line = adapter_line(&entry(AdapterKind::Software));
        assert!(line.contains("--gpu-allow-software"), "{line}");
        assert!(!adapter_line(&entry(AdapterKind::Discrete)).contains("software"));
        assert!(adapter_line(&entry(AdapterKind::Discrete)).contains("0x10de"));
    }

    #[test]
    fn store_state_reads_the_record_of_the_adapter() {
        let dir = tempfile::tempdir().unwrap();
        let store = GpuStore::new(dir.path());
        let caps = GpuCaps::portable("Test GPU", AdapterKind::Discrete);
        let empty = store_state(Some(&store), &caps);
        assert!(!empty.calibration && empty.bench_report.is_none());
        store
            .update(&AdapterKey::of(&caps), |r| {
                r.bench_report = Some("/r.json".into())
            })
            .unwrap();
        let st = store_state(Some(&store), &caps);
        assert_eq!(st.bench_report.as_deref(), Some("/r.json"));
        assert!(
            st.file
                .unwrap()
                .starts_with(&dir.path().display().to_string())
        );
        assert!(store_state(None, &caps).file.is_none());
    }

    #[test]
    fn chosen_text_lists_limits_budget_and_store() {
        let caps = GpuCaps::portable("Test GPU", AdapterKind::Discrete);
        let c = ChosenAdapter {
            index: 1,
            problems: Vec::new(),
            heaps: "unknown (test)".into(),
            features: vec!["TIMESTAMP_QUERY".into()],
            budget_bytes: 512 * MIB,
            budget_source: "auto",
            store: StoreState::default(),
            caps,
        };
        let t = chosen_text(&c);
        for want in [
            "chosen        #1 Test GPU (Discrete)",
            "storage binding 128 MiB",
            "heaps         unknown (test)",
            "features      TIMESTAMP_QUERY",
            "problems      none",
            "budget        512 MiB (auto)",
            "benchmark     none (run `terrane gpu bench`)",
        ] {
            assert!(t.contains(want), "missing `{want}` in\n{t}");
        }
    }
}
