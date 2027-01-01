//! How a build child is started (plan 2.9 "Thread counts", 2.10 "GPU memory budget", 5 "CLI").
//!
//! The app never builds in its own process: it saves a snapshot of the document and starts
//! `terrane build --progress json` (or `terrane plan --json` for the estimate) as a child
//! process. This module decides the child's command line:
//!
//! - **Threads**: a number in the profile is clamped to 1 ... C; Auto is C - 1 (the build-child
//!   rule of plan 2.9); Inherit is the app's own thread setting (C - 1 for Auto). While the child
//!   runs the app has no preview and one thread for other work
//!   (`EngineBridge::set_build_running`), so both
//!   together stay within C plus the UI thread.
//! - **Compute**: the profile's policy goes to the child in the profile file; Inherit becomes the
//!   app's policy on the command line (`--compute`). The app's compute adapter is passed with
//!   `--gpu-adapter`, and `--gpu-allow-software` when the app itself was allowed a software
//!   adapter.
//! - **Memory budget split**: the app and the child share one budget, the process limit of the
//!   app (half the RAM, `Budget::default_limit`). The app keeps what it uses after it made room
//!   ([`crate::room`]), at least its
//!   build-time cache (1 GiB) plus the viewport textures (plan 2.9 example: about 0.5 GB); the
//!   child gets the rest, or less when the profile asks for less.
//! - **GPU budget split**: while a build runs the app's GPU pool shrinks to 256 MiB (plan 2.10);
//!   with a GPU budget set in the preferences the child gets that budget minus the app's share.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use terrane_core::build::profile::MIN_MEM_BUDGET;
use terrane_core::eval::threads::{Role, ThreadSetting, auto_threads};
use terrane_core::gpu::types::ComputePolicy;

/// Environment variable naming the `terrane` command the app starts (tests and development
/// builds, where the command is not next to the app).
pub const CLI_ENV: &str = "TERRANE_CLI";
/// File name of the command next to the app's executable.
pub const CLI_NAME: &str = "terrane";
/// Memory the app keeps for itself while a build runs: the cache shrinks to 1 GiB
/// (`engine_bridge::BUILD_CACHE_BYTES`) and the viewport textures take about 0.5 GB
/// (plan 2.9, "Memory with parallel jobs", example for a build child started from the app).
pub const APP_SHARE_MIN_BYTES: u64 = (1 << 30) + (512 << 20);
/// The app's GPU pool while a build runs, in MiB (plan 2.10; `engine_bridge::BUILD_GPU_BYTES`).
pub const APP_GPU_SHARE_MIB: u64 = 256;
/// Smallest GPU budget the command accepts, in MiB (plan 2.10: user range from 256 MiB).
pub const MIN_GPU_MIB: u64 = 256;

/// What the child is asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildMode {
    /// `terrane plan --json`: the estimate, the tiles and the backend of every node.
    Plan,
    /// `terrane build --progress json`.
    Build,
}

/// The settings the app hands to a child, resolved once when it starts.
#[derive(Clone, Debug, PartialEq)]
pub struct ChildSettings {
    pub threads: u32,
    /// `Some` when the profile inherits the app's policy; `None` lets the profile decide.
    pub compute: Option<ComputePolicy>,
    pub gpu_adapter: Option<String>,
    pub gpu_allow_software: bool,
    pub gpu_mem_mib: Option<u64>,
    pub mem_budget: u64,
}

/// The facts of the app that the child settings come from.
#[derive(Clone, Debug, PartialEq)]
pub struct AppFacts {
    /// C, the cores the process may use.
    pub cores: u32,
    /// The app's own thread count (its setting, `--threads`, `TERRANE_THREADS`).
    pub app_threads: u32,
    pub app_policy: ComputePolicy,
    /// The app's compute adapter when it is usable.
    pub adapter: Option<String>,
    /// The app was allowed a software adapter (`--gpu-allow-software`).
    pub allow_software: bool,
    /// The GPU budget of the preferences in MiB (`None` = Auto).
    pub gpu_mem_pref_mib: Option<u64>,
    /// The shared memory budget of app and child in bytes.
    pub total_budget: u64,
    /// The app's resident memory in bytes: for a build, after the app made room.
    pub app_rss: u64,
}

/// Threads of the child for the profile's setting (plan 2.9 table "Thread counts").
pub fn child_threads(setting: ThreadSetting, app_threads: u32, cores: u32) -> u32 {
    let cores = cores.max(1);
    match setting {
        ThreadSetting::Count(n) => n.clamp(1, cores),
        ThreadSetting::Auto => auto_threads(Role::BuildChild, cores),
        ThreadSetting::Inherit => app_threads.clamp(1, cores),
    }
}

/// The child's memory budget: what the app does not keep, at most what the profile asks for,
/// never below the smallest budget a profile may have.
pub fn child_budget(total: u64, app_rss: u64, profile_budget: Option<u64>) -> u64 {
    let app_share = app_rss.max(APP_SHARE_MIN_BYTES);
    let room = total.saturating_sub(app_share);
    profile_budget
        .map_or(room, |asked| asked.min(room))
        .max(MIN_MEM_BUDGET)
}

/// The child's GPU budget in MiB: the preference minus the app's pool; `None` = the child's
/// own Auto rule.
pub fn child_gpu_mib(pref_mib: Option<u64>) -> Option<u64> {
    pref_mib.map(|m| m.saturating_sub(APP_GPU_SHARE_MIB).max(MIN_GPU_MIB))
}

impl ChildSettings {
    /// Resolve the child settings for a profile's threads, compute-inherit flag and budget.
    pub fn resolve(
        facts: &AppFacts,
        threads: ThreadSetting,
        inherit_compute: bool,
        profile_budget: Option<u64>,
    ) -> Self {
        Self {
            threads: child_threads(threads, facts.app_threads, facts.cores),
            compute: inherit_compute.then_some(facts.app_policy),
            gpu_adapter: facts.adapter.clone(),
            gpu_allow_software: facts.adapter.is_some() && facts.allow_software,
            gpu_mem_mib: child_gpu_mib(facts.gpu_mem_pref_mib),
            mem_budget: child_budget(facts.total_budget, facts.app_rss, profile_budget),
        }
    }
}

/// The command-line name of a compute policy (`--compute`).
pub const fn compute_flag(p: ComputePolicy) -> &'static str {
    match p {
        ComputePolicy::Auto => "auto",
        ComputePolicy::CpuOnly => "cpu",
        ComputePolicy::GpuPreferred => "gpu",
    }
}

/// The arguments of the child (after the program name).
pub fn child_args(
    mode: ChildMode,
    project: &Path,
    profile_json: &Path,
    out_dir: &Path,
    s: &ChildSettings,
) -> Vec<OsString> {
    let mut a: Vec<OsString> = match mode {
        ChildMode::Plan => vec!["plan".into(), project.into(), "--json".into()],
        ChildMode::Build => vec![
            "build".into(),
            project.into(),
            "--progress".into(),
            "json".into(),
        ],
    };
    a.push("--profile-json".into());
    a.push(profile_json.into());
    a.push("--out".into());
    a.push(out_dir.into());
    a.push("--threads".into());
    a.push(s.threads.to_string().into());
    a.push("--mem-budget".into());
    a.push(s.mem_budget.to_string().into());
    if let Some(p) = s.compute {
        a.push("--compute".into());
        a.push(compute_flag(p).into());
    }
    if let Some(adapter) = &s.gpu_adapter {
        a.push("--gpu-adapter".into());
        a.push(adapter.into());
    }
    if s.gpu_allow_software {
        a.push("--gpu-allow-software".into());
    }
    if let Some(m) = s.gpu_mem_mib {
        a.push("--gpu-mem".into());
        a.push(format!("{m}M").into());
    }
    a
}

/// The `terrane` command: [`CLI_ENV`], else the file next to the app's executable.
pub fn find_cli() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(CLI_ENV) {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let exe = std::env::current_exe().ok()?;
    let p = exe.parent()?.join(CLI_NAME);
    p.is_file().then_some(p)
}

/// The output folder of a build: the profile's template filled in; a relative result is
/// placed next to the document, or in the home folder for an unsaved document.
pub fn resolve_out_dir(template_filled: &str, doc_path: Option<&Path>, home: &Path) -> PathBuf {
    let p = PathBuf::from(template_filled);
    if p.is_absolute() {
        return p;
    }
    let base = doc_path
        .and_then(Path::parent)
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(home);
    base.join(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> AppFacts {
        AppFacts {
            cores: 4,
            app_threads: 3,
            app_policy: ComputePolicy::CpuOnly,
            adapter: Some("llvmpipe".into()),
            allow_software: true,
            gpu_mem_pref_mib: Some(1024),
            total_budget: 8 << 30,
            app_rss: 1 << 30,
        }
    }

    #[test]
    fn threads_follow_the_build_child_rule_of_plan_2_9() {
        assert_eq!(child_threads(ThreadSetting::Auto, 3, 4), 3);
        assert_eq!(child_threads(ThreadSetting::Inherit, 2, 4), 2);
        assert_eq!(child_threads(ThreadSetting::Count(9), 3, 4), 4);
        assert_eq!(child_threads(ThreadSetting::Count(0), 3, 4), 1);
        assert_eq!(child_threads(ThreadSetting::Auto, 1, 1), 1);
    }

    #[test]
    fn the_child_gets_the_budget_the_app_does_not_keep() {
        let gib = 1u64 << 30;
        // the app keeps at least 1.5 GiB
        assert_eq!(
            child_budget(8 * gib, gib, None),
            8 * gib - APP_SHARE_MIN_BYTES
        );
        // or what it uses now
        assert_eq!(child_budget(8 * gib, 3 * gib, None), 5 * gib);
        // a smaller profile budget wins, a larger one is cut
        assert_eq!(child_budget(8 * gib, 3 * gib, Some(2 * gib)), 2 * gib);
        assert_eq!(child_budget(8 * gib, 3 * gib, Some(7 * gib)), 5 * gib);
        // never below the smallest profile budget
        assert_eq!(child_budget(gib, 3 * gib, None), MIN_MEM_BUDGET);
    }

    #[test]
    fn the_gpu_budget_leaves_the_apps_pool() {
        assert_eq!(child_gpu_mib(None), None);
        assert_eq!(child_gpu_mib(Some(1024)), Some(768));
        assert_eq!(child_gpu_mib(Some(300)), Some(MIN_GPU_MIB));
    }

    #[test]
    fn build_arguments_carry_threads_compute_adapter_and_budgets() {
        let s = ChildSettings::resolve(&facts(), ThreadSetting::Inherit, true, None);
        let a = child_args(
            ChildMode::Build,
            Path::new("/p/a.terrane"),
            Path::new("/p/profile.json"),
            Path::new("/o"),
            &s,
        );
        let text: Vec<String> = a.iter().map(|s| s.to_string_lossy().into()).collect();
        let joined = text.join(" ");
        assert!(joined.starts_with("build /p/a.terrane --progress json --profile-json"));
        assert!(joined.contains("--out /o --threads 3"));
        assert!(joined.contains(&format!(
            "--mem-budget {}",
            (8u64 << 30) - APP_SHARE_MIN_BYTES
        )));
        assert!(joined.contains("--compute cpu"));
        assert!(joined.contains("--gpu-adapter llvmpipe --gpu-allow-software --gpu-mem 768M"));
    }

    #[test]
    fn a_profile_policy_is_left_to_the_profile_file() {
        let mut f = facts();
        f.adapter = None;
        f.gpu_mem_pref_mib = None;
        let s = ChildSettings::resolve(&f, ThreadSetting::Count(2), false, Some(1 << 30));
        let a = child_args(
            ChildMode::Plan,
            Path::new("a"),
            Path::new("p"),
            Path::new("o"),
            &s,
        );
        let text: Vec<String> = a.iter().map(|s| s.to_string_lossy().into()).collect();
        assert_eq!(&text[..3], ["plan", "a", "--json"]);
        assert!(
            !text
                .iter()
                .any(|t| t.starts_with("--compute") || t.starts_with("--gpu"))
        );
        assert!(text.contains(&(1u64 << 30).to_string()));
        assert!(!s.gpu_allow_software);
    }

    #[test]
    fn relative_output_folders_sit_next_to_the_document() {
        let home = Path::new("/home/u");
        assert_eq!(
            resolve_out_dir("alps-Draft 1K", Some(Path::new("/w/alps.terrane")), home),
            PathBuf::from("/w/alps-Draft 1K")
        );
        assert_eq!(resolve_out_dir("x", None, home), PathBuf::from("/home/u/x"));
        assert_eq!(
            resolve_out_dir("x", Some(Path::new("a.terrane")), home),
            PathBuf::from("/home/u/x")
        );
        assert_eq!(resolve_out_dir("/abs", None, home), PathBuf::from("/abs"));
    }
}
