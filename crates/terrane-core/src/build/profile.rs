//! Build profiles (plan 5 "Profiles", 2.9 "Settings", 2.10 "Compute setting").
//!
//! Owner: B2. A profile is everything a build needs besides the project: resolution, tile size,
//! context resolution, area, seed, memory budget, threads, compute policy, GPU failure rule,
//! output folder and the Output nodes to write. Profiles are plain data (serde); the driver
//! resolves the `Inherit`/`Auto` values once at the start of a build.
//!
//! Built-in profiles (labels approved in `docs/names.md`): Draft 1K, Preview 4K, Final 8K,
//! Large 16K, Huge 64K, World 256K (tiles only), Region x4.

use crate::eval::request::{DEFAULT_CONTEXT_RES, MAX_CONTEXT_RES};
use crate::eval::threads::ThreadSetting;
use crate::eval::tiled::TILE_PX;
use crate::gpu::types::ComputePolicy;
use crate::graph::NodeId;
use crate::region::DRect;
use serde::{Deserialize, Serialize};

/// Smallest build resolution (pixels across the world width). Tests build at 64 px.
pub const MIN_RES: u32 = 16;
/// Largest build resolution: 256K (plan 2.5 "Size arithmetic").
pub const MAX_RES: u32 = 262_144;
/// Smallest and largest build tile edge in pixels (the store accepts any size; 16 keeps tile
/// files sensible, 16384 is the largest single-file image).
pub const TILE_RANGE: (u32, u32) = (16, 16_384);
/// Smallest context resolution G.
pub const MIN_CONTEXT_RES: u32 = 64;
/// Smallest memory budget a profile may ask for (256 MiB).
pub const MIN_MEM_BUDGET: u64 = 256 << 20;
/// With the default rule a GPU failure recomputes at most this many finished tiles; above it
/// the build stops with a resumable journal (plan B2 scope).
pub const DEFAULT_RECOMPUTE_MAX_TILES: u64 = 256;
/// Default output folder template.
pub const DEFAULT_OUT_DIR: &str = "{project}-{profile}";
/// The document setting that holds a project's saved build profiles: an array of profile
/// objects (the `--profile-json` format). The CLI (B4) reads it and the Build tab (A9) writes it.
pub const PROFILES_SETTING: &str = "build_profiles";

/// The profiles saved in a document's settings (setting [`PROFILES_SETTING`]), and one message
/// for each entry that does not parse (that entry is skipped).
pub fn saved_profiles(
    settings: &serde_json::Map<String, serde_json::Value>,
) -> (Vec<BuildProfile>, Vec<String>) {
    let Some(serde_json::Value::Array(items)) = settings.get(PROFILES_SETTING) else {
        return (Vec::new(), Vec::new());
    };
    let mut profiles = Vec::new();
    let mut skipped = Vec::new();
    for item in items {
        match serde_json::from_value::<BuildProfile>(item.clone()) {
            Ok(p) => profiles.push(p),
            Err(e) => skipped.push(format!("a saved build profile is skipped: {e}")),
        }
    }
    (profiles, skipped)
}

/// The compute field of a profile (plan 2.10: Inherit, Auto after benchmark, Auto, CPU only,
/// GPU preferred).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileCompute {
    /// The policy of the process (`--compute`, `TERRANE_COMPUTE`, Settings).
    #[default]
    Inherit,
    /// Auto when a `terrane gpu bench` report is stored for this adapter and driver, else CPU.
    AutoAfterBenchmark,
    Auto,
    CpuOnly,
    GpuPreferred,
}

impl ProfileCompute {
    /// The policy of a build: `inherited` is the process policy, `has_bench_report` whether a
    /// benchmark report of the current adapter exists.
    pub fn resolve(self, inherited: ComputePolicy, has_bench_report: bool) -> ComputePolicy {
        match self {
            ProfileCompute::Inherit => inherited,
            ProfileCompute::AutoAfterBenchmark => ComputePolicy::after_benchmark(has_bench_report),
            ProfileCompute::Auto => ComputePolicy::Auto,
            ProfileCompute::CpuOnly => ComputePolicy::CpuOnly,
            ProfileCompute::GpuPreferred => ComputePolicy::GpuPreferred,
        }
    }
}

/// What a build does when a GPU tile fails three times (plan B2 scope).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnGpuFailure {
    /// The node moves to the CPU; its finished tiles and their dependants are computed again.
    Recompute,
    /// The build ends cleanly with a resumable journal and prints the recompute cost.
    Stop,
}

impl OnGpuFailure {
    /// The rule of a profile: `None` = recompute up to [`DEFAULT_RECOMPUTE_MAX_TILES`] tiles,
    /// stop above.
    pub fn decide(rule: Option<OnGpuFailure>, tiles_to_recompute: u64) -> OnGpuFailure {
        match rule {
            Some(r) => r,
            None if tiles_to_recompute <= DEFAULT_RECOMPUTE_MAX_TILES => OnGpuFailure::Recompute,
            None => OnGpuFailure::Stop,
        }
    }
}

/// A build profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildProfile {
    pub name: String,
    /// Pixels across the world width.
    pub res: u32,
    /// Tile edge of the sweep and the scratch store in pixels.
    pub tile: u32,
    /// Context resolution G (plan 2.5: `S = min(context_res, node max_res, sim_res)`).
    pub context_res: u32,
    /// Area of a region build in world metres; `None` = the whole world.
    pub region: Option<DRect>,
    /// Seed of the build; `None` = the document seed.
    pub seed: Option<u64>,
    /// Add the variant index to the seed (seed variants, HL15).
    pub vary_seed: bool,
    /// Do not read or write the evaluation cache.
    pub bypass_cache: bool,
    /// Memory budget in bytes; `None` = the budget the process was given.
    pub mem_budget: Option<u64>,
    pub threads: ThreadSetting,
    pub compute: ProfileCompute,
    /// Nice +10 and the idle IO class for the build process.
    pub low_priority: bool,
    /// `None` = the default rule ([`OnGpuFailure::decide`]).
    pub on_gpu_failure: Option<OnGpuFailure>,
    /// Output folder template; tokens `{project}`, `{profile}`, `{res}`.
    pub out_dir: String,
    /// The Output nodes to write; empty = every Output node of the graph.
    pub outputs: Vec<NodeId>,
}

impl Default for BuildProfile {
    fn default() -> Self {
        Self {
            name: "Custom".into(),
            res: 1024,
            tile: TILE_PX,
            context_res: DEFAULT_CONTEXT_RES,
            region: None,
            seed: None,
            vary_seed: false,
            bypass_cache: false,
            mem_budget: None,
            threads: ThreadSetting::Inherit,
            compute: ProfileCompute::Inherit,
            low_priority: false,
            on_gpu_failure: None,
            out_dir: DEFAULT_OUT_DIR.into(),
            outputs: Vec::new(),
        }
    }
}

/// `(label, res, context_res)` of the built-in profiles.
const BUILT_IN: &[(&str, u32, u32)] = &[
    ("Draft 1K", 1024, 1024),
    ("Preview 4K", 4096, 2048),
    ("Final 8K", 8192, 4096),
    ("Large 16K", 16_384, 4096),
    ("Huge 64K", 65_536, 8192),
    ("World 256K", 262_144, 8192),
    ("Region x4", 16_384, 4096),
];

impl BuildProfile {
    /// A profile with a name, resolution and context resolution; everything else default.
    pub fn new(name: &str, res: u32, context_res: u32) -> Self {
        Self {
            name: name.into(),
            res,
            context_res,
            ..Self::default()
        }
    }

    /// The built-in profiles in menu order.
    pub fn built_in() -> Vec<BuildProfile> {
        BUILT_IN
            .iter()
            .map(|&(name, res, ctx)| Self::new(name, res, ctx))
            .collect()
    }

    /// A built-in profile by label.
    pub fn built_in_named(name: &str) -> Option<BuildProfile> {
        Self::built_in().into_iter().find(|p| p.name == name)
    }

    /// The seed of variant `variant` (0 for a single build) given the document seed.
    pub fn effective_seed(&self, document_seed: u64, variant: u64) -> u64 {
        let base = self.seed.unwrap_or(document_seed);
        if self.vary_seed {
            base.wrapping_add(variant)
        } else {
            base
        }
    }

    /// The output folder: the template with its tokens filled in.
    pub fn out_dir_for(&self, project: &str) -> String {
        self.out_dir
            .replace("{project}", project)
            .replace("{profile}", &self.name)
            .replace("{res}", &self.res.to_string())
    }

    /// Everything that keeps this profile from being built, in plain sentences.
    pub fn problems(&self) -> Vec<String> {
        let mut v = Vec::new();
        if !(MIN_RES..=MAX_RES).contains(&self.res) {
            v.push(format!(
                "Resolution {} is outside {MIN_RES} ... {MAX_RES}.",
                self.res
            ));
        }
        if !(TILE_RANGE.0..=TILE_RANGE.1).contains(&self.tile) {
            v.push(format!(
                "Tile size {} is outside {} ... {}.",
                self.tile, TILE_RANGE.0, TILE_RANGE.1
            ));
        }
        if !(MIN_CONTEXT_RES..=MAX_CONTEXT_RES).contains(&self.context_res) {
            v.push(format!(
                "Context resolution {} is outside {MIN_CONTEXT_RES} ... {MAX_CONTEXT_RES}.",
                self.context_res
            ));
        }
        if self.mem_budget.is_some_and(|b| b < MIN_MEM_BUDGET) {
            v.push("The memory budget must be at least 256 MiB.".into());
        }
        if let ThreadSetting::Count(0) = self.threads {
            v.push("Threads must be 1 or more.".into());
        }
        if let Some(r) = &self.region {
            let s = r.size();
            if !(s.x > 0.0 && s.y > 0.0 && s.x.is_finite() && s.y.is_finite()) {
                v.push("The build region is empty.".into());
            }
        }
        if self.out_dir.trim().is_empty() {
            v.push("The output folder is empty.".into());
        }
        v
    }

    /// Parse a profile from JSON (`--profile-json`); missing fields take their defaults.
    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| format!("bad build profile: {e}"))
    }

    /// The profile as pretty JSON.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn saved_profiles_skip_entries_that_do_not_parse() {
        let mut settings = serde_json::Map::new();
        assert_eq!(saved_profiles(&settings), (Vec::new(), Vec::new()));
        let good = serde_json::to_value(BuildProfile::new("Mine", 2048, 1024)).unwrap();
        settings.insert(
            PROFILES_SETTING.into(),
            serde_json::json!([good, {"res": "not a number"}]),
        );
        let (profiles, skipped) = saved_profiles(&settings);
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name, "Mine");
        assert_eq!(skipped.len(), 1);
    }
    use glam::DVec2;

    #[test]
    fn built_in_profiles_are_valid_and_named() {
        let all = BuildProfile::built_in();
        let names: Vec<_> = all.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Draft 1K",
                "Preview 4K",
                "Final 8K",
                "Large 16K",
                "Huge 64K",
                "World 256K",
                "Region x4"
            ]
        );
        for p in &all {
            assert!(p.problems().is_empty(), "{}: {:?}", p.name, p.problems());
        }
        assert_eq!(BuildProfile::built_in_named("Final 8K").unwrap().res, 8192);
        assert!(BuildProfile::built_in_named("nope").is_none());
    }

    #[test]
    fn json_round_trip_and_defaults() {
        let mut p = BuildProfile::new("x", 2048, 1024);
        p.region = Some(DRect::new(DVec2::ZERO, DVec2::splat(100.0)));
        p.on_gpu_failure = Some(OnGpuFailure::Stop);
        p.compute = ProfileCompute::AutoAfterBenchmark;
        p.threads = ThreadSetting::Count(3);
        p.outputs = vec![NodeId(4)];
        let back = BuildProfile::from_json(&p.to_json()).unwrap();
        assert_eq!(back, p);
        let partial = BuildProfile::from_json(r#"{"res": 512}"#).unwrap();
        assert_eq!(partial.res, 512);
        assert_eq!(partial.tile, TILE_PX);
        assert!(BuildProfile::from_json("{").is_err());
    }

    #[test]
    fn problems_name_bad_values() {
        let bad = |f: &dyn Fn(&mut BuildProfile)| {
            let mut p = BuildProfile::default();
            f(&mut p);
            p.problems().len()
        };
        assert_eq!(bad(&|_| {}), 0);
        assert_eq!(bad(&|p| p.res = 8), 1);
        assert_eq!(bad(&|p| p.tile = 1 << 20), 1);
        assert_eq!(bad(&|p| p.context_res = 1 << 20), 1);
        assert_eq!(bad(&|p| p.mem_budget = Some(1)), 1);
        assert_eq!(bad(&|p| p.threads = ThreadSetting::Count(0)), 1);
        assert_eq!(bad(&|p| p.out_dir = " ".into()), 1);
        assert_eq!(
            bad(&|p| p.region = Some(DRect::new(DVec2::ZERO, DVec2::new(0.0, 5.0)))),
            1
        );
    }

    #[test]
    fn compute_and_gpu_failure_rules() {
        use ComputePolicy::*;
        assert_eq!(
            ProfileCompute::Inherit.resolve(GpuPreferred, false),
            GpuPreferred
        );
        assert_eq!(
            ProfileCompute::AutoAfterBenchmark.resolve(Auto, false),
            CpuOnly
        );
        assert_eq!(
            ProfileCompute::AutoAfterBenchmark.resolve(CpuOnly, true),
            Auto
        );
        assert_eq!(ProfileCompute::CpuOnly.resolve(Auto, true), CpuOnly);
        assert_eq!(OnGpuFailure::decide(None, 256), OnGpuFailure::Recompute);
        assert_eq!(OnGpuFailure::decide(None, 257), OnGpuFailure::Stop);
        assert_eq!(
            OnGpuFailure::decide(Some(OnGpuFailure::Recompute), 10_000),
            OnGpuFailure::Recompute
        );
        assert_eq!(
            OnGpuFailure::decide(Some(OnGpuFailure::Stop), 1),
            OnGpuFailure::Stop
        );
    }

    #[test]
    fn seeds_and_out_dir() {
        let mut p = BuildProfile::new("Final 8K", 8192, 4096);
        assert_eq!(p.effective_seed(7, 3), 7);
        p.vary_seed = true;
        assert_eq!(p.effective_seed(7, 3), 10);
        p.seed = Some(100);
        assert_eq!(p.effective_seed(7, 0), 100);
        assert_eq!(p.out_dir_for("isle"), "isle-Final 8K");
        p.out_dir = "{project}/{res}".into();
        assert_eq!(p.out_dir_for("isle"), "isle/8192");
    }
}
