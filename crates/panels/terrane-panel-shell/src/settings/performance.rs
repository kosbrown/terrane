//! Settings > Performance (plan 2.9 "Settings", plan 2.10 "Device selection", "GPU memory
//! budget", "Self-test" and "Benchmark").
//!
//! - **CPU**: Threads (Auto or 1 ... C, with the detected core count and the count in use now)
//!   and Low-priority builds.
//! - **GPU**: Compute (Auto, CPU only, GPU preferred), GPU adapter (Auto or an adapter that
//!   `terrane gpu info` lists, with the type, driver and limits of the adapter in use) and GPU
//!   memory budget (Auto or 256 MiB ... 16 GiB). The adapter and the budget are read when the app
//!   starts; the page says so.
//! - **Self-test**: the stored state of every GPU kernel on this adapter and driver, and
//!   "Run self-test" (`terrane gpu selftest`).
//! - **Benchmark**: "Run benchmark" (`terrane gpu bench`) and the path of its report. Until a
//!   benchmark has calibrated this adapter, the page says that GPU speed figures are estimates.

use std::path::PathBuf;

use egui::Ui;
use serde_json::{Value, json};
use terrane_app_core::panel::AppCtx;
use terrane_app_core::state::prefs::Prefs;
use terrane_core::eval::threads::{ThreadSetting, available_cores};
use terrane_core::gpu::types::{AdapterKind, ComputePolicy, GpuCaps, SelfTest};
use terrane_panel_build::launch::find_cli;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::controls::{Button, checkbox, section_header, tag};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::popup_menu::PopupMenu;
use terrane_ui_kit::widgets::segmented::Segmented;

use super::appearance::{note, row};
use crate::gpu_tools::{
    AdapterArgs, AdapterListing, GpuCommand, GpuJob, adapters_of, bench_dir, command_args,
    selftest_counts,
};

/// Labels of the Compute switch, in [`COMPUTE_POLICIES`] order (names.md "Compute settings").
pub const COMPUTE_LABELS: [&str; 3] = ["Auto", "CPU only", "GPU preferred"];
/// The policies of the Compute switch.
pub const COMPUTE_POLICIES: [ComputePolicy; 3] = [
    ComputePolicy::Auto,
    ComputePolicy::CpuOnly,
    ComputePolicy::GpuPreferred,
];

/// GPU memory budgets offered besides Auto, in MiB (plan 2.10: user range 256 MiB to 16 GiB).
pub const GPU_BUDGETS_MIB: [u64; 7] = [256, 512, 1024, 2048, 4096, 8192, 16384];

/// The first option of the Threads, GPU adapter and GPU memory budget pop-ups.
const AUTO: &str = "Auto";
/// Width of the pop-up buttons in points.
const POPUP_WIDTH: f32 = 220.0;
/// Bytes in a mebibyte.
const MIB: u64 = 1 << 20;

/// The GPU commands of the page and what they found.
#[derive(Default)]
pub struct GpuTools {
    info: Option<GpuJob>,
    selftest: Option<GpuJob>,
    bench: Option<GpuJob>,
    bench_out: Option<PathBuf>,
}

impl GpuTools {
    /// Draw the page into `ui`, editing `prefs`.
    pub fn page_ui(&mut self, ui: &mut Ui, prefs: &mut Prefs, cx: &mut AppCtx<'_>) {
        self.start_info_once(prefs);
        cpu_section(ui, prefs, cx);
        ui.add_space(4.0);
        self.gpu_section(ui, prefs, cx);
        ui.add_space(4.0);
        self.selftest_section(ui, prefs, cx);
        ui.add_space(4.0);
        self.bench_section(ui, prefs, cx);
    }

    /// Pick up finished commands (a toast for the self-test and the benchmark); true when one
    /// finished.
    pub fn poll(&mut self, cx: &mut AppCtx<'_>) -> bool {
        let mut any = false;
        if let Some(j) = &mut self.info {
            any |= j.poll();
        }
        if let Some(j) = &mut self.selftest
            && j.poll()
        {
            any = true;
            let (status, text) = selftest_toast(j);
            cx.app.toast(status, text);
        }
        if let Some(j) = &mut self.bench
            && j.poll()
        {
            any = true;
            let (status, text) = bench_toast(j, self.bench_out.as_ref());
            cx.app.toast(status, text);
        }
        any
    }

    /// A command is running.
    pub fn running(&self) -> bool {
        [&self.info, &self.selftest, &self.bench]
            .into_iter()
            .flatten()
            .any(GpuJob::running)
    }

    /// The state for scripts: which commands run, how they ended, the report path.
    pub fn probe(&self) -> Value {
        let state = |j: &Option<GpuJob>| match j {
            None => json!(null),
            Some(j) if j.running() => json!("running"),
            Some(j) => json!(if j.result().is_some_and(|r| r.ok) {
                "done"
            } else {
                "failed"
            }),
        };
        json!({
            "info": state(&self.info),
            "selftest": state(&self.selftest),
            "bench": state(&self.bench),
            "report": self.report_path().map(|p| p.display().to_string()),
            "adapters": self.adapters().iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
        })
    }

    /// `terrane gpu info` once, for the adapter pop-up.
    fn start_info_once(&mut self, prefs: &Prefs) {
        if self.info.is_none() {
            self.info = Some(start(GpuCommand::Info, adapter_args(prefs, None)));
        }
    }

    /// The adapters `terrane gpu info` listed (empty until it has answered).
    fn adapters(&self) -> Vec<AdapterListing> {
        self.info
            .as_ref()
            .and_then(GpuJob::result)
            .and_then(|r| r.json.as_ref())
            .map(adapters_of)
            .unwrap_or_default()
    }

    fn report_path(&self) -> Option<PathBuf> {
        let ok = self.bench.as_ref()?.result()?.ok;
        ok.then(|| {
            self.bench_out
                .as_ref()
                .map(|d| d.join(crate::gpu_tools::BENCH_REPORT_FILE))
        })?
    }

    fn gpu_section(&mut self, ui: &mut Ui, prefs: &mut Prefs, cx: &mut AppCtx<'_>) {
        section_header(ui, "GPU");
        compute_row(ui, &mut prefs.perf.compute);
        let caps = cx.gpu.compute.as_ref().map(|c| c.executor.caps().clone());
        adapter_row(
            ui,
            &mut prefs.perf.gpu_adapter,
            &self.adapters(),
            caps.as_ref(),
        );
        match &caps {
            Some(c) => note(ui, &adapter_summary(c)),
            None => note(ui, &no_gpu_text(cx.gpu.device_lost.as_deref())),
        }
        budget_row(ui, &mut prefs.perf.gpu_mem_budget);
        note(
            ui,
            "The GPU adapter and the GPU memory budget take effect at the next start.",
        );
    }

    fn selftest_section(&mut self, ui: &mut Ui, prefs: &Prefs, cx: &mut AppCtx<'_>) {
        section_header(ui, "Self-test");
        kernel_rows(ui, cx);
        ui.horizontal(|ui| {
            let running = self.selftest.as_ref().is_some_and(GpuJob::running);
            let r = ui.add_enabled(!running, Button::new("Run self-test"));
            if r.clicked() {
                let args = adapter_args(prefs, cx.gpu.compute.as_ref().map(|c| c.executor.caps()));
                self.selftest = Some(start(GpuCommand::SelfTest, args));
            }
            job_state(ui, self.selftest.as_ref());
        });
        note(
            ui,
            "A kernel that did not pass runs on the CPU. The self-test of the app's adapter is \
             read again at the next start.",
        );
    }

    fn bench_section(&mut self, ui: &mut Ui, prefs: &Prefs, cx: &mut AppCtx<'_>) {
        section_header(ui, "Benchmark");
        let status = cx.gpu.compute.as_ref().map(|c| c.executor.status());
        let status = status.unwrap_or_default();
        if status.outdated_bench {
            note(
                ui,
                "The benchmark of this adapter is from an older version of Terrane and is not \
                 used. Run it again.",
            );
        } else if !status.bench_report {
            note(
                ui,
                "GPU speed figures are an estimate until a benchmark has calibrated this adapter.",
            );
        }
        ui.horizontal(|ui| {
            let running = self.bench.as_ref().is_some_and(GpuJob::running);
            let r = ui.add_enabled(!running, Button::new("Run benchmark"));
            if r.clicked() {
                self.start_bench(prefs, cx);
            }
            job_state(ui, self.bench.as_ref());
        });
        if let Some(p) = self.report_path() {
            note(ui, &format!("Report: {}", p.display()));
        }
    }

    fn start_bench(&mut self, prefs: &Prefs, cx: &AppCtx<'_>) {
        let Some(out) = bench_dir() else {
            self.bench = Some(GpuJob::not_started(
                GpuCommand::Bench,
                "no folder for the report (HOME is not set)",
            ));
            return;
        };
        let caps = cx.gpu.compute.as_ref().map(|c| c.executor.caps());
        let args = adapter_args(prefs, caps);
        self.bench = Some(match find_cli() {
            Some(cli) => GpuJob::start(
                GpuCommand::Bench,
                &cli,
                command_args(GpuCommand::Bench, &args, &out),
            ),
            None => GpuJob::not_started(GpuCommand::Bench, NO_CLI),
        });
        self.bench_out = Some(out);
    }
}

/// Why a GPU command did not start.
const NO_CLI: &str = "the terrane command was not found next to the app (or in TERRANE_CLI)";

/// Start `command` (not the benchmark: it needs a report folder).
fn start(command: GpuCommand, args: AdapterArgs) -> GpuJob {
    match find_cli() {
        Some(cli) => GpuJob::start(
            command,
            &cli,
            command_args(command, &args, std::path::Path::new(".")),
        ),
        None => GpuJob::not_started(command, NO_CLI),
    }
}

/// The adapter choice of the settings, and software allowed when the app runs on one.
fn adapter_args(prefs: &Prefs, caps: Option<&GpuCaps>) -> AdapterArgs {
    AdapterArgs {
        adapter: prefs.perf.gpu_adapter.clone(),
        allow_software: caps.is_some_and(|c| c.allow_software),
    }
}

/// The Threads text of a setting: `auto` or the number.
pub fn threads_text(t: ThreadSetting) -> String {
    match t {
        ThreadSetting::Count(n) => n.to_string(),
        ThreadSetting::Auto | ThreadSetting::Inherit => "auto".into(),
    }
}

/// The id of a compute policy (`auto`, `cpu`, `gpu`, as in prefs.json).
pub const fn compute_id(p: ComputePolicy) -> &'static str {
    match p {
        ComputePolicy::Auto => "auto",
        ComputePolicy::CpuOnly => "cpu",
        ComputePolicy::GpuPreferred => "gpu",
    }
}

fn cpu_section(ui: &mut Ui, prefs: &mut Prefs, cx: &AppCtx<'_>) {
    section_header(ui, "CPU");
    let cores = available_cores();
    threads_row(ui, &mut prefs.perf.threads, cores);
    note(
        ui,
        &format!(
            "Detected cores: {cores}. In use now: {}. Results do not depend on the thread count.",
            thread_count_text(cx.app.bridge.effective_threads())
        ),
    );
    checkbox(ui, &mut prefs.perf.low_priority, "Low-priority builds");
    note(
        ui,
        "Builds started from the app run at low priority, so the window stays responsive.",
    );
}

fn thread_count_text(n: u32) -> String {
    if n == 1 {
        "1 thread".into()
    } else {
        format!("{n} threads")
    }
}

/// The Threads pop-up: Auto, then 1 ... `cores`.
fn threads_row(ui: &mut Ui, setting: &mut ThreadSetting, cores: u32) {
    let options = thread_options(cores);
    let labels: Vec<&str> = options.iter().map(String::as_str).collect();
    let mut index = thread_index(*setting, cores);
    row(ui, "Threads", |ui| {
        ui.add(PopupMenu::new("Threads", &mut index, &labels).width(POPUP_WIDTH));
    });
    let chosen = thread_setting_at(index);
    if chosen != thread_setting_at(thread_index(*setting, cores)) {
        *setting = chosen;
    }
}

/// "Auto", "1", ..., "`cores`".
pub fn thread_options(cores: u32) -> Vec<String> {
    std::iter::once(AUTO.to_string())
        .chain((1..=cores.max(1)).map(|n| n.to_string()))
        .collect()
}

/// The pop-up index of a setting (a count above the cores shows as the largest count).
pub fn thread_index(setting: ThreadSetting, cores: u32) -> usize {
    match setting {
        ThreadSetting::Count(n) => n.clamp(1, cores.max(1)) as usize,
        ThreadSetting::Auto | ThreadSetting::Inherit => 0,
    }
}

/// The setting of a pop-up index.
pub fn thread_setting_at(index: usize) -> ThreadSetting {
    match u32::try_from(index) {
        Ok(0) | Err(_) => ThreadSetting::Auto,
        Ok(n) => ThreadSetting::Count(n),
    }
}

fn compute_row(ui: &mut Ui, policy: &mut ComputePolicy) {
    let mut index = COMPUTE_POLICIES
        .iter()
        .position(|p| p == policy)
        .unwrap_or(0);
    row(ui, "Compute", |ui| {
        ui.add(Segmented::new("Compute", &mut index, &COMPUTE_LABELS));
    });
    if let Some(p) = COMPUTE_POLICIES.get(index) {
        *policy = *p;
    }
}

/// The GPU adapter pop-up: Auto, the listed adapters, and the app's own and the stored choice
/// when the list does not hold them.
fn adapter_row(
    ui: &mut Ui,
    choice: &mut Option<String>,
    listed: &[AdapterListing],
    caps: Option<&GpuCaps>,
) {
    let options = adapter_options(listed, caps.map(|c| c.adapter_name.as_str()), choice);
    let labels: Vec<&str> = options.iter().map(String::as_str).collect();
    let current = choice
        .as_ref()
        .and_then(|c| options.iter().position(|o| o == c))
        .unwrap_or(0);
    let mut index = current;
    row(ui, "GPU adapter", |ui| {
        ui.add(PopupMenu::new("GPU adapter", &mut index, &labels).width(POPUP_WIDTH));
    });
    if index != current {
        *choice = (index > 0).then(|| options[index].clone());
    }
    if let Some(a) = listed.iter().find(|a| Some(&a.name) == choice.as_ref()) {
        note(ui, &format!("{}: {}, driver {}", a.name, a.kind, a.driver));
    }
}

/// The options of the GPU adapter pop-up, without repeats.
pub fn adapter_options(
    listed: &[AdapterListing],
    in_use: Option<&str>,
    stored: &Option<String>,
) -> Vec<String> {
    let mut v = vec![AUTO.to_string()];
    let names = listed
        .iter()
        .map(|a| a.name.as_str())
        .chain(in_use)
        .chain(stored.as_deref());
    for n in names {
        if !v.iter().any(|o| o == n) {
            v.push(n.to_string());
        }
    }
    v
}

/// One line on the adapter in use: name, type, driver and the limits the runtime checks.
pub fn adapter_summary(c: &GpuCaps) -> String {
    let [wx, wy, wz] = c.max_compute_workgroup_size;
    format!(
        "In use: {} ({}, {}). Limits: buffer {} MiB, storage binding {} MiB, {} storage \
         buffers, workgroup {wx} x {wy} x {wz}.",
        c.adapter_name,
        kind_word(c.kind),
        if c.driver.is_empty() {
            "driver unknown"
        } else {
            c.driver.as_str()
        },
        c.max_buffer_size / MIB,
        c.max_storage_buffer_binding_size / MIB,
        c.max_storage_buffers_per_shader_stage,
    )
}

/// The adapter type in words.
pub const fn kind_word(k: AdapterKind) -> &'static str {
    match k {
        AdapterKind::Discrete => "discrete",
        AdapterKind::Integrated => "integrated",
        AdapterKind::Virtual => "virtual",
        AdapterKind::Software => "software, not a speed measurement",
        AdapterKind::Other => "other",
    }
}

fn no_gpu_text(device_lost: Option<&str>) -> String {
    match device_lost {
        Some(why) => format!("The GPU was lost ({why}); every node runs on the CPU."),
        None => "No GPU in use: every node runs on the CPU.".into(),
    }
}

/// The GPU memory budget pop-up: Auto or one of [`GPU_BUDGETS_MIB`] (and a stored other value).
fn budget_row(ui: &mut Ui, budget_mib: &mut Option<u64>) {
    let values = budget_values(*budget_mib);
    let options: Vec<String> = values.iter().map(|v| budget_text(*v)).collect();
    let labels: Vec<&str> = options.iter().map(String::as_str).collect();
    let current = values.iter().position(|v| v == budget_mib).unwrap_or(0);
    let mut index = current;
    row(ui, "GPU memory budget", |ui| {
        ui.add(PopupMenu::new("GPU memory budget", &mut index, &labels).width(POPUP_WIDTH));
    });
    if index != current {
        *budget_mib = values.get(index).copied().flatten();
    }
}

/// Auto, the offered budgets, and `stored` when it is another value.
pub fn budget_values(stored: Option<u64>) -> Vec<Option<u64>> {
    let mut v: Vec<Option<u64>> = std::iter::once(None)
        .chain(GPU_BUDGETS_MIB.iter().map(|m| Some(*m)))
        .collect();
    if stored.is_some() && !v.contains(&stored) {
        v.push(stored);
    }
    v
}

/// "Auto", "512 MiB", "2 GiB".
pub fn budget_text(mib: Option<u64>) -> String {
    match mib {
        None => AUTO.into(),
        Some(m) if m >= 1024 && m % 1024 == 0 => format!("{} GiB", m / 1024),
        Some(m) => format!("{m} MiB"),
    }
}

/// One row per GPU kernel: the node's label and its stored self-test state.
fn kernel_rows(ui: &mut Ui, cx: &AppCtx<'_>) {
    let Some(compute) = &cx.gpu.compute else {
        note(ui, "No GPU kernels in use: every node runs on the CPU.");
        return;
    };
    let reg = cx.app.registry();
    let mut rows: Vec<(String, SelfTest)> = compute
        .kernels
        .iter()
        .map(|k| {
            let spec = k.spec();
            let label = reg
                .spec(spec.type_id)
                .map_or(spec.type_id.to_string(), |s| s.label.to_string());
            let state = compute.executor.selftest(spec.type_id, spec.kernel_version);
            (label, state)
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let t = tokens(ui.ctx());
    egui::Grid::new("terrane-settings-kernels")
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            for (label, state) in &rows {
                ui.label(TextRole::Body.rich(label).color(t.text));
                let (word, status) = selftest_word(*state);
                tag(ui, word, status);
                ui.end_row();
            }
        });
}

/// The word and colour of a stored self-test state.
pub const fn selftest_word(s: SelfTest) -> (&'static str, Option<Status>) {
    match s {
        SelfTest::Passed => ("Passed", Some(Status::Ok)),
        SelfTest::Failed => ("Failed", Some(Status::Error)),
        SelfTest::Pending => ("Not run", None),
    }
}

/// "Running for 4 s", "Done in 12 s", "Failed: <why>" after a command's button.
fn job_state(ui: &mut Ui, job: Option<&GpuJob>) {
    let Some(j) = job else {
        return;
    };
    let t = tokens(ui.ctx());
    let (text, color) = match j.result() {
        None => (
            format!("Running for {:.0} s", j.elapsed_s()),
            t.text_secondary,
        ),
        Some(r) if r.ok => (format!("Done in {:.0} s", r.seconds), t.ok),
        Some(r) => (format!("Failed: {}", r.message), t.error),
    };
    ui.add(egui::Label::new(TextRole::Caption.rich(&text).color(color)).wrap());
}

fn selftest_toast(j: &GpuJob) -> (Status, String) {
    match j.result() {
        Some(r) if r.ok => match r.json.as_ref().and_then(selftest_counts) {
            Some((passed, 0)) => (
                Status::Ok,
                format!("Self-test: all {passed} GPU kernels passed."),
            ),
            Some((passed, other)) => (
                Status::Warning,
                format!(
                    "Self-test: {passed} GPU kernels passed, {other} did not; they run on the CPU."
                ),
            ),
            None => (Status::Ok, "Self-test finished.".into()),
        },
        Some(r) => (Status::Error, format!("Self-test failed: {}", r.message)),
        None => (Status::Info, "Self-test is running.".into()),
    }
}

fn bench_toast(j: &GpuJob, out: Option<&PathBuf>) -> (Status, String) {
    match (j.result(), out) {
        (Some(r), Some(dir)) if r.ok => (
            Status::Ok,
            format!(
                "Benchmark finished. Report: {}",
                dir.join(crate::gpu_tools::BENCH_REPORT_FILE).display()
            ),
        ),
        (Some(r), _) => (Status::Error, format!("Benchmark failed: {}", r.message)),
        (None, _) => (Status::Info, "Benchmark is running.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_offer_auto_and_every_core() {
        assert_eq!(thread_options(4), ["Auto", "1", "2", "3", "4"]);
        assert_eq!(thread_index(ThreadSetting::Auto, 4), 0);
        assert_eq!(thread_index(ThreadSetting::Count(3), 4), 3);
        assert_eq!(thread_index(ThreadSetting::Count(64), 4), 4);
        assert_eq!(thread_setting_at(0), ThreadSetting::Auto);
        assert_eq!(thread_setting_at(2), ThreadSetting::Count(2));
        assert_eq!(threads_text(ThreadSetting::Count(2)), "2");
        assert_eq!(threads_text(ThreadSetting::Inherit), "auto");
    }

    #[test]
    fn compute_labels_are_the_approved_names_in_policy_order() {
        assert_eq!(COMPUTE_LABELS, ["Auto", "CPU only", "GPU preferred"]);
        let ids: Vec<&str> = COMPUTE_POLICIES.iter().map(|p| compute_id(*p)).collect();
        assert_eq!(ids, ["auto", "cpu", "gpu"]);
    }

    #[test]
    fn budgets_cover_the_user_range_and_keep_a_stored_value() {
        let v = budget_values(None);
        assert_eq!(v.first(), Some(&None));
        assert_eq!(v.last(), Some(&Some(16384)));
        assert_eq!(budget_values(Some(768)).last(), Some(&Some(768)));
        assert_eq!(budget_values(Some(512)).len(), v.len());
        assert_eq!(budget_text(None), "Auto");
        assert_eq!(budget_text(Some(512)), "512 MiB");
        assert_eq!(budget_text(Some(2048)), "2 GiB");
        assert_eq!(budget_text(Some(1536)), "1536 MiB");
    }

    #[test]
    fn adapter_options_list_each_name_once() {
        let listed = vec![AdapterListing {
            name: "llvmpipe".into(),
            kind: "Software".into(),
            driver: "llvmpipe".into(),
        }];
        let o = adapter_options(&listed, Some("llvmpipe"), &Some("Radeon".into()));
        assert_eq!(o, ["Auto", "llvmpipe", "Radeon"]);
        assert_eq!(adapter_options(&[], None, &None), ["Auto"]);
    }

    #[test]
    fn the_adapter_summary_names_type_and_limits() {
        let c = GpuCaps::portable("mock", AdapterKind::Software);
        let s = adapter_summary(&c);
        assert!(s.starts_with("In use: mock (software, not a speed measurement"));
        assert!(s.contains("buffer 256 MiB"), "{s}");
        assert!(s.contains("storage binding 128 MiB"), "{s}");
        assert_eq!(selftest_word(SelfTest::Pending).0, "Not run");
    }
}
