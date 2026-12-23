//! `terrane cache` (plan 5 "CLI"). Owner: B4.
//!
//! The caches Terrane keeps on disk: the scratch folder of a build (`<out>/.terrane-build`:
//! the tile store and the journal a `--resume` continues from) and the GPU cache (self-test
//! results, calibration and benchmark reports, `TERRANE_GPU_STORE` or
//! `$XDG_CACHE_HOME/terrane/gpu`). The evaluation cache lives in memory only.
//!
//! - `terrane cache info [DIR...]`: sizes and files of the GPU cache and, for each build output
//!   folder, its scratch folder with the journal state (tiles done, complete, stopped).
//! - `terrane cache clear [DIR...] [--gpu]`: deletes the scratch folders of the given output
//!   folders (the built files stay), and with `--gpu` the GPU cache.
//!
//! The result is one JSON object on stdout.

use crate::{CliError, emit};
use clap::Subcommand;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use terrane_core::build::driver::scratch_dir;
use terrane_core::build::journal::{self, JOURNAL_NAME};

/// `terrane cache`.
#[derive(Subcommand, Debug)]
pub enum CacheCommand {
    /// Show the GPU cache and the scratch folders of build output folders.
    Info {
        /// Build output folders.
        dirs: Vec<PathBuf>,
    },
    /// Delete the scratch folders of build output folders (not the built files).
    Clear {
        /// Build output folders.
        dirs: Vec<PathBuf>,
        /// Also delete the GPU cache (self-tests, calibration, benchmark reports).
        #[arg(long)]
        gpu: bool,
    },
}

/// Runs `terrane cache`.
pub fn main(c: &CacheCommand) -> Result<(), CliError> {
    let v = match c {
        CacheCommand::Info { dirs } => info(dirs, gpu_cache_dir().as_deref()),
        CacheCommand::Clear { dirs, gpu } => {
            clear(dirs, gpu.then(gpu_cache_dir).flatten().as_deref())?
        }
    };
    emit(&format!("{v}\n"))
}

/// The GPU cache folder of this process (feature `gpu`).
#[cfg(feature = "gpu")]
fn gpu_cache_dir() -> Option<PathBuf> {
    terrane_gpu::store::GpuStore::from_env().map(|s| s.dir().to_path_buf())
}

/// Without the feature `gpu` the binary keeps no GPU cache.
#[cfg(not(feature = "gpu"))]
fn gpu_cache_dir() -> Option<PathBuf> {
    None
}

/// Files and bytes below `dir` (0 and 0 when it does not exist).
pub fn usage(dir: &Path) -> (u64, u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => usage(&e.path()),
            Ok(_) => (1, e.metadata().map_or(0, |m| m.len())),
            Err(_) => (0, 0),
        })
        .fold((0, 0), |(f, b), (f2, b2)| (f + f2, b + b2))
}

fn dir_json(dir: &Path) -> Value {
    let (files, bytes) = usage(dir);
    json!({
        "path": dir.display().to_string(),
        "exists": dir.is_dir(),
        "files": files,
        "bytes": bytes,
    })
}

/// The scratch folder of one output folder, with its journal state.
pub fn scratch_json(out_dir: &Path) -> Value {
    let scratch = scratch_dir(out_dir);
    let mut v = dir_json(&scratch);
    let path = scratch.join(JOURNAL_NAME);
    if path.is_file() {
        v["journal"] = match journal::read(&path) {
            Ok(j) => json!({
                "tiles": j.tiles.len(),
                "complete": j.complete,
                "stopped": j.stopped,
                "runs": j.starts,
            }),
            Err(e) => json!({"error": e.to_string()}),
        };
    }
    v
}

/// `cache info`.
pub fn info(dirs: &[PathBuf], gpu: Option<&Path>) -> Value {
    json!({
        "gpu": gpu.map(dir_json),
        "builds": dirs.iter().map(|d| scratch_json(d)).collect::<Vec<_>>(),
    })
}

/// Deletes `dir` and everything below it; a missing folder counts as 0 bytes.
fn remove(dir: &Path) -> Result<Value, CliError> {
    let (files, bytes) = usage(dir);
    if dir.is_dir() {
        std::fs::remove_dir_all(dir)
            .map_err(|e| CliError::Failed(format!("cannot delete {}: {e}", dir.display())))?;
    }
    Ok(json!({"path": dir.display().to_string(), "files": files, "bytes": bytes}))
}

/// `cache clear`: the scratch folders of `dirs`, and the GPU cache when `gpu` is given.
pub fn clear(dirs: &[PathBuf], gpu: Option<&Path>) -> Result<Value, CliError> {
    let builds = dirs
        .iter()
        .map(|d| remove(&scratch_dir(d)))
        .collect::<Result<Vec<_>, _>>()?;
    let gpu = gpu.map(remove).transpose()?;
    Ok(json!({"deleted": {"builds": builds, "gpu": gpu}}))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn info_and_clear_a_scratch_folder_and_a_gpu_cache() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let scratch = scratch_dir(&out);
        std::fs::create_dir_all(scratch.join("store")).unwrap();
        std::fs::write(scratch.join("store/a.ttl"), [0u8; 10]).unwrap();
        std::fs::write(
            scratch.join(JOURNAL_NAME),
            "{\"t\":\"tile\",\"layer\":\"l\",\"tx\":0,\"ty\":0,\"blake3\":\"00\"}\n",
        )
        .unwrap();
        std::fs::write(out.join("height.png"), [1u8; 4]).unwrap();
        let gpu = dir.path().join("gpu");
        std::fs::create_dir_all(&gpu).unwrap();
        std::fs::write(gpu.join("x.json"), "{}").unwrap();

        let v = info(std::slice::from_ref(&out), Some(&gpu));
        let b = &v["builds"][0];
        assert_eq!(b["files"], 2);
        assert_eq!(b["journal"]["tiles"], 1);
        assert_eq!(b["journal"]["complete"], false);
        assert_eq!(v["gpu"]["files"], 1);

        let d = clear(std::slice::from_ref(&out), Some(&gpu)).unwrap();
        assert_eq!(d["deleted"]["builds"][0]["files"], 2);
        assert!(!scratch.exists() && !gpu.exists());
        // the built files stay
        assert!(out.join("height.png").is_file());
        // clearing again is not an error
        let again = clear(&[out], None).unwrap();
        assert_eq!(again["deleted"]["builds"][0]["bytes"], 0);
        assert!(again["deleted"]["gpu"].is_null());
    }
}
