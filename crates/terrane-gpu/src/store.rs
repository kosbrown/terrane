//! Stored self-test and calibration results under `$XDG_CACHE_HOME/terrane/gpu/` (plan 2.10
//! "Self-test", "Backend choice"). Owner: GP2.
//!
//! One JSON file per adapter and driver: `<id>.json`, where `<id>` is a hash of the adapter
//! name, vendor, device, kind, driver and driver info ([`AdapterKey`]). A new driver version
//! gives a new key, so nothing stored for the old driver is used and the self-test runs again.
//! Inside the file the self-test results are keyed by `"<type_id>@<kernel_version>"`, so a new
//! kernel version is tested again too.
//!
//! Files are written atomically (a temporary file, then a rename). A missing file is an empty
//! record; a file that does not parse, has another format version or belongs to another adapter
//! is reported and treated as empty: nothing from it is trusted.
//!
//! The calibration and the benchmark mark also carry [`BENCH_RUNTIME`]: a change of the GPU
//! runtime changes the speeds, so those of another runtime are dropped on load and the record
//! asks for a new benchmark ([`AdapterRecord::outdated_bench`]). The self-tests stay.

use crate::calibrate::Calibration;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use terrane_core::gpu::cost::CostTable;
use terrane_core::gpu::types::{AdapterKind, GpuCaps, SelfTest};
use thiserror::Error;

/// Format version of the stored file.
pub const STORE_VERSION: u32 = 1;

/// Version of what a benchmark measures: how the runtime sends, splits and reads back a job, and
/// how the bytes of a job are counted. Raise it when a change there makes the stored speeds
/// wrong. Files of version 1.2.8 and older have no number (0).
pub const BENCH_RUNTIME: u32 = 1;

/// Overrides the store directory (tests, portable installs). Read by [`GpuStore::from_env`].
pub const STORE_DIR_ENV: &str = "TERRANE_GPU_STORE";

/// What identifies an adapter and its driver. Limits are not part of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterKey {
    pub adapter_name: String,
    pub vendor: u32,
    pub device: u32,
    pub kind: AdapterKind,
    pub driver: String,
    pub driver_info: String,
}

impl AdapterKey {
    /// The key of the adapter and driver in a capability record.
    pub fn of(caps: &GpuCaps) -> Self {
        Self {
            adapter_name: caps.adapter_name.clone(),
            vendor: caps.vendor,
            device: caps.device,
            kind: caps.kind,
            driver: caps.driver.clone(),
            driver_info: caps.driver_info.clone(),
        }
    }

    /// 16 hex digits: the file name stem. Equal to the device hash of the backend tag.
    pub fn id(&self) -> String {
        let mut c = GpuCaps::portable(&self.adapter_name, self.kind);
        c.vendor = self.vendor;
        c.device = self.device;
        c.driver = self.driver.clone();
        c.driver_info = self.driver_info.clone();
        format!("{:016x}", c.device_hash())
    }

    /// One line for logs: name, driver, driver info.
    pub fn describe(&self) -> String {
        let info = if self.driver_info.is_empty() {
            String::new()
        } else {
            format!(" ({})", self.driver_info)
        };
        format!(
            "{} [{:?}], driver {}{info}",
            self.adapter_name, self.kind, self.driver
        )
    }
}

/// The stored result of one kernel version's self-test.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SelfTestRecord {
    /// `Passed` or `Failed` (a `Pending` record is never stored).
    pub state: SelfTest,
    /// Largest difference to the CPU reference over all outputs, in units of the output scale.
    pub max_abs: f32,
    /// Largest RMS difference over all outputs, in units of the output scale.
    pub rms: f32,
    /// Values outside the tolerance (summed over the outputs).
    pub outliers: u64,
    /// Side of the probe in pixels.
    pub probe_px: u32,
    /// Short text: what failed, or "within tolerance".
    pub detail: String,
}

/// Everything stored for one adapter and driver.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdapterRecord {
    pub version: u32,
    pub key: AdapterKey,
    /// Keyed by `"<type_id>@<kernel_version>"` ([`CostTable::key`]).
    pub selftests: BTreeMap<String, SelfTestRecord>,
    #[serde(default)]
    pub calibration: Option<Calibration>,
    /// Path of the `terrane gpu bench` report made on this adapter and driver (GP6 sets it);
    /// "Auto after benchmark" is Auto only when it is set.
    #[serde(default)]
    pub bench_report: Option<String>,
    /// [`BENCH_RUNTIME`] of the calibration and the report.
    #[serde(default)]
    pub bench_runtime: u32,
    /// The stored benchmark was of another runtime and is gone: a new one is needed.
    #[serde(default)]
    pub outdated_bench: bool,
}

impl AdapterRecord {
    /// An empty record for `key`.
    pub fn new(key: AdapterKey) -> Self {
        Self {
            version: STORE_VERSION,
            key,
            selftests: BTreeMap::new(),
            calibration: None,
            bench_report: None,
            bench_runtime: BENCH_RUNTIME,
            outdated_bench: false,
        }
    }

    /// Drops the benchmark of another runtime, and remembers that there was one.
    fn drop_outdated_bench(&mut self) {
        if self.bench_runtime != BENCH_RUNTIME {
            let calibration = self.calibration.take().is_some();
            let report = self.bench_report.take().is_some();
            self.outdated_bench |= calibration || report;
            self.bench_runtime = BENCH_RUNTIME;
        }
    }

    /// The stored self-test of a kernel version.
    pub fn selftest(&self, type_id: &str, kernel_version: u32) -> Option<&SelfTestRecord> {
        self.selftests.get(&CostTable::key(type_id, kernel_version))
    }

    /// Store the self-test of a kernel version. `Pending` removes the entry.
    pub fn set_selftest(&mut self, type_id: &str, kernel_version: u32, r: SelfTestRecord) {
        let key = CostTable::key(type_id, kernel_version);
        if r.state == SelfTest::Pending {
            self.selftests.remove(&key);
        } else {
            self.selftests.insert(key, r);
        }
    }

    /// True if a `terrane gpu bench` report is stored for this adapter and driver.
    pub fn has_bench_report(&self) -> bool {
        self.bench_report.is_some()
    }
}

/// Errors of the store. None of them is fatal: the caller treats the record as empty.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum StoreError {
    #[error("GPU store {path}: {msg}")]
    Io { path: String, msg: String },
    #[error("GPU store {path}: not a valid record ({msg}); ignored")]
    Parse { path: String, msg: String },
    #[error("GPU store {path}: format version {found}, expected {STORE_VERSION}; ignored")]
    Version { path: String, found: u32 },
    #[error("GPU store {path}: belongs to another adapter or driver; ignored")]
    OtherAdapter { path: String },
}

/// The directory of stored GPU results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuStore {
    dir: PathBuf,
}

impl GpuStore {
    /// A store in `dir` (created on the first save).
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `$XDG_CACHE_HOME/terrane/gpu`, or `$HOME/.cache/terrane/gpu` when `XDG_CACHE_HOME` is
    /// unset, empty or relative (XDG base directory rules). `None` without either.
    pub fn default_dir_from(xdg_cache_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
        let xdg = xdg_cache_home
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        let base = match xdg {
            Some(p) => p,
            None => {
                let h = home
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())?;
                h.join(".cache")
            }
        };
        Some(base.join("terrane").join("gpu"))
    }

    /// [`GpuStore::default_dir_from`] with the process environment.
    pub fn default_dir() -> Option<PathBuf> {
        Self::default_dir_from(
            std::env::var("XDG_CACHE_HOME").ok().as_deref(),
            std::env::var("HOME").ok().as_deref(),
        )
    }

    /// The store of this process: `TERRANE_GPU_STORE` if set, else [`GpuStore::default_dir`].
    pub fn from_env() -> Option<Self> {
        match std::env::var(STORE_DIR_ENV) {
            Ok(d) if !d.is_empty() => Some(Self::new(d)),
            _ => Self::default_dir().map(Self::new),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file of an adapter and driver.
    pub fn path(&self, key: &AdapterKey) -> PathBuf {
        self.dir.join(format!("{}.json", key.id()))
    }

    /// The stored record of `key`. A missing file is `Ok(empty record)`. On any error the
    /// caller should use [`AdapterRecord::new`] (nothing from a bad file is trusted).
    pub fn load(&self, key: &AdapterKey) -> Result<AdapterRecord, StoreError> {
        let path = self.path(key);
        let p = path.display().to_string();
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(AdapterRecord::new(key.clone()));
            }
            Err(e) => {
                return Err(StoreError::Io {
                    path: p,
                    msg: e.to_string(),
                });
            }
        };
        // the version first, so a newer format is reported as such
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| StoreError::Parse {
            path: p.clone(),
            msg: e.to_string(),
        })?;
        let found = v.get("version").and_then(serde_json::Value::as_u64);
        if found != Some(u64::from(STORE_VERSION)) {
            return Err(StoreError::Version {
                path: p,
                found: found.and_then(|x| u32::try_from(x).ok()).unwrap_or(0),
            });
        }
        let mut rec: AdapterRecord = serde_json::from_value(v).map_err(|e| StoreError::Parse {
            path: p.clone(),
            msg: e.to_string(),
        })?;
        if &rec.key != key {
            return Err(StoreError::OtherAdapter { path: p });
        }
        rec.drop_outdated_bench();
        Ok(rec)
    }

    /// [`GpuStore::load`], with an empty record (and the error) when the file is bad.
    pub fn load_or_empty(&self, key: &AdapterKey) -> (AdapterRecord, Option<StoreError>) {
        match self.load(key) {
            Ok(r) => (r, None),
            Err(e) => (AdapterRecord::new(key.clone()), Some(e)),
        }
    }

    /// Write a record atomically (temporary file in the same directory, then rename).
    pub fn save(&self, rec: &AdapterRecord) -> Result<PathBuf, StoreError> {
        let path = self.path(&rec.key);
        let io = |e: std::io::Error| StoreError::Io {
            path: path.display().to_string(),
            msg: e.to_string(),
        };
        fs::create_dir_all(&self.dir).map_err(io)?;
        let text = serde_json::to_string_pretty(rec).map_err(|e| StoreError::Io {
            path: path.display().to_string(),
            msg: e.to_string(),
        })?;
        let tmp = self
            .dir
            .join(format!(".{}.{}.tmp", rec.key.id(), std::process::id()));
        {
            let mut f = fs::File::create(&tmp).map_err(io)?;
            f.write_all(text.as_bytes()).map_err(io)?;
            f.sync_all().map_err(io)?;
        }
        fs::rename(&tmp, &path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            io(e)
        })?;
        Ok(path)
    }

    /// Load, change and save a record (an unreadable file is replaced). A record that has a
    /// benchmark after `f` needs no new one.
    pub fn update(
        &self,
        key: &AdapterKey,
        f: impl FnOnce(&mut AdapterRecord),
    ) -> Result<AdapterRecord, StoreError> {
        let (mut rec, _) = self.load_or_empty(key);
        f(&mut rec);
        rec.outdated_bench &= rec.calibration.is_none() && rec.bench_report.is_none();
        self.save(&rec)?;
        Ok(rec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(driver: &str) -> AdapterKey {
        let mut c = GpuCaps::portable("Test GPU", AdapterKind::Discrete);
        c.vendor = 0x10de;
        c.device = 0x2204;
        c.driver = driver.into();
        c.driver_info = "1.2.3".into();
        AdapterKey::of(&c)
    }

    fn rec(state: SelfTest) -> SelfTestRecord {
        SelfTestRecord {
            state,
            max_abs: 1e-7,
            rms: 1e-8,
            outliers: 0,
            probe_px: 256,
            detail: "within tolerance".into(),
        }
    }

    #[test]
    fn key_id_is_the_device_hash_and_changes_with_the_driver() {
        let mut c = GpuCaps::portable("Test GPU", AdapterKind::Discrete);
        c.driver = "drv".into();
        let k = AdapterKey::of(&c);
        assert_eq!(k.id(), format!("{:016x}", c.device_hash()));
        assert_eq!(k.id().len(), 16);
        assert_ne!(key("drv 1").id(), key("drv 2").id());
        // limits are not part of the key
        c.max_buffer_size *= 2;
        assert_eq!(AdapterKey::of(&c).id(), k.id());
        assert!(
            key("drv")
                .describe()
                .contains("Test GPU [Discrete], driver drv (1.2.3)")
        );
    }

    #[test]
    fn default_dir_follows_xdg() {
        assert_eq!(
            GpuStore::default_dir_from(Some("/x/cache"), Some("/home/u")),
            Some(PathBuf::from("/x/cache/terrane/gpu"))
        );
        // unset, empty or relative XDG_CACHE_HOME: $HOME/.cache
        for x in [None, Some(""), Some("rel/cache")] {
            assert_eq!(
                GpuStore::default_dir_from(x, Some("/home/u")),
                Some(PathBuf::from("/home/u/.cache/terrane/gpu"))
            );
        }
        assert_eq!(GpuStore::default_dir_from(None, None), None);
        assert_eq!(GpuStore::default_dir_from(None, Some("rel")), None);
    }

    #[test]
    fn record_round_trips_and_missing_is_empty() {
        let d = tempfile::tempdir().expect("tmp");
        let s = GpuStore::new(d.path().join("gpu"));
        let k = key("drv 1");
        let empty = s.load(&k).expect("missing file is empty");
        assert_eq!(empty, AdapterRecord::new(k.clone()));
        let mut r = AdapterRecord::new(k.clone());
        r.set_selftest("basic.noise", 2, rec(SelfTest::Passed));
        r.set_selftest("basic.blur", 1, rec(SelfTest::Failed));
        r.set_selftest("basic.gone", 1, rec(SelfTest::Pending)); // not stored
        let p = s.save(&r).expect("save");
        assert_eq!(p, s.path(&k));
        let back = s.load(&k).expect("load");
        assert_eq!(back, r);
        assert_eq!(back.selftests.len(), 2);
        assert_eq!(
            back.selftest("basic.noise", 2).map(|r| r.state),
            Some(SelfTest::Passed)
        );
        assert_eq!(back.selftest("basic.noise", 3), None);
        assert!(!back.has_bench_report());
        // another driver: its own (empty) record
        assert!(s.load(&key("drv 2")).expect("load").selftests.is_empty());
        // update
        let u = s
            .update(&k, |r| r.bench_report = Some("/tmp/report.json".into()))
            .expect("update");
        assert!(u.has_bench_report());
        assert_eq!(s.load(&k).expect("load").selftests.len(), 2);
        // no temporary file left behind
        let names: Vec<_> = fs::read_dir(s.dir())
            .expect("dir")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec![format!("{}.json", k.id())]);
    }

    /// A file of version 1.2.7, as that version wrote it.
    fn file_of_1_2_7(k: &AdapterKey) -> String {
        let key = serde_json::to_string(k).expect("json");
        format!(
            r#"{{"version": 1, "key": {key},
            "selftests": {{"basic.noise@2": {{"state": "Passed", "max_abs": 1e-7, "rms": 1e-8,
                "outliers": 0, "probe_px": 256, "detail": "within tolerance"}}}},
            "calibration": {{
                "table": {{"up_rate": 1e9, "down_rate": 5e8, "t_fixed_ns": 1e5, "kernels": {{
                    "basic.noise@2": {{"gpu_ns_per_px": 0.01, "cpu_wall_ns_per_px": 10.0}}}}}},
                "kernels": [], "strip_rows": 64, "side": 1024, "cpu_threads": 3,
                "software": false, "adapter_kind": "Discrete", "notes": []}},
            "bench_report": "/tmp/report.json"}}"#
        )
    }

    #[test]
    fn a_benchmark_of_an_older_runtime_is_dropped_and_asks_for_a_new_one() {
        let d = tempfile::tempdir().expect("tmp");
        let s = GpuStore::new(d.path());
        let k = key("drv");
        fs::write(s.path(&k), file_of_1_2_7(&k)).expect("write");
        // the same file with the number of this runtime is good: only the number is missing
        let v =
            file_of_1_2_7(&k).replacen('{', &format!("{{\"bench_runtime\": {BENCH_RUNTIME},"), 1);
        let good: AdapterRecord = serde_json::from_str(&v).expect("record");
        assert!(good.calibration.expect("calibration").is_usable());

        let r = s.load(&k).expect("load");
        assert!(r.outdated_bench && r.calibration.is_none() && !r.has_bench_report());
        assert!(r.selftest("basic.noise", 2).is_some(), "self-tests stay");
        // another change keeps the request for a new benchmark
        s.update(&k, |r| r.set_selftest("a.b", 1, rec(SelfTest::Passed)))
            .expect("update");
        assert!(s.load(&k).expect("load").outdated_bench);
        // a new benchmark ends it
        s.update(&k, |r| r.bench_report = Some("/tmp/new.json".into()))
            .expect("update");
        let r = s.load(&k).expect("load");
        assert!(!r.outdated_bench && r.has_bench_report());
        assert_eq!(r.bench_runtime, BENCH_RUNTIME);
    }

    #[test]
    fn bad_files_are_reported_and_ignored() {
        let d = tempfile::tempdir().expect("tmp");
        let s = GpuStore::new(d.path());
        let k = key("drv");
        fs::write(s.path(&k), "{ not json").expect("write");
        assert!(matches!(s.load(&k), Err(StoreError::Parse { .. })));
        let (r, e) = s.load_or_empty(&k);
        assert!(r.selftests.is_empty());
        assert!(e.is_some());
        fs::write(s.path(&k), r#"{"version": 99}"#).expect("write");
        assert!(matches!(
            s.load(&k),
            Err(StoreError::Version { found: 99, .. })
        ));
        fs::write(s.path(&k), r#"{"version": 1, "key": 3}"#).expect("write");
        assert!(matches!(s.load(&k), Err(StoreError::Parse { .. })));
        // a valid record of another adapter under this name
        let other = AdapterRecord::new(key("other"));
        fs::write(s.path(&k), serde_json::to_string(&other).expect("json")).expect("write");
        assert!(matches!(s.load(&k), Err(StoreError::OtherAdapter { .. })));
        // update replaces the bad file
        let mut fresh = rec(SelfTest::Passed);
        fresh.detail = "x".into();
        s.update(&k, |r| r.set_selftest("a.b", 1, fresh.clone()))
            .expect("update");
        assert_eq!(s.load(&k).expect("load").selftest("a.b", 1), Some(&fresh));
    }

    #[test]
    fn unwritable_directory_is_an_error_not_a_panic() {
        let d = tempfile::tempdir().expect("tmp");
        let file = d.path().join("file");
        fs::write(&file, "x").expect("write");
        let s = GpuStore::new(file.join("sub"));
        let e = s.save(&AdapterRecord::new(key("d"))).unwrap_err();
        assert!(matches!(e, StoreError::Io { .. }), "{e}");
    }
}
