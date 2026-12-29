//! The folder layout of the package and the tar.gz.
//!
//! ```text
//! terrane-<version>-linux-<arch>/
//!   bin/terrane, bin/terrane-app          the CLI and the app (debug info stripped)
//!   assets/templates/, examples/, tour/   share data read at run time
//!   share/applications/terrane.desktop    menu entry (install.sh writes the absolute path)
//!   share/icons/hicolor/scalable/apps/terrane.svg
//!   docs/gpu-benchmark.md                 how to measure a GPU (docs/perf/gpu/README.md)
//!   share/terrane/blender/terrane_live_link-<version>.zip   the Blender add-on (GPL-3.0-or-later)
//!   licenses/                             licence files of crates, fonts, icons and the add-on
//!   install.sh, README.md, LICENSE, THIRD-PARTY.md
//! ```
//!
//! The app finds `assets/templates`, `assets/examples` and `assets/tour` by walking up from its
//! own executable (or through `TERRANE_ASSETS`), so `assets/` sits next to `bin/`. Fonts, icons, palettes and presets are
//! compiled into the binaries and are not copied.
//!
//! The archive is reproducible: entries sorted by name, owner 0, one fixed modification time
//! (the last commit's time) and gzip without a time stamp.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The two binaries, by file name (the same in the target folder and in `bin/`).
pub const BINARIES: &[&str] = &["terrane", "terrane-app"];

/// Asset folders copied as they are (relative to the workspace root and to the package).
const ASSET_DIRS: &[&str] = &["assets/templates", "assets/examples", "assets/tour"];

/// Files copied from the workspace: (source, place in the package).
const COPIED_FILES: &[(&str, &str)] = &[
    ("README.md", "README.md"),
    ("LICENSE", "LICENSE"),
    ("THIRD-PARTY.md", "THIRD-PARTY.md"),
    ("docs/perf/gpu/README.md", "docs/gpu-benchmark.md"),
    ("packaging/install.sh", "install.sh"),
    (
        "packaging/terrane.desktop",
        "share/applications/terrane.desktop",
    ),
    (
        "packaging/terrane.svg",
        "share/icons/hicolor/scalable/apps/terrane.svg",
    ),
];

/// Files that must be executable in the package.
const EXECUTABLES: &[&str] = &["bin/terrane", "bin/terrane-app", "install.sh"];

/// Name of the package folder and archive stem.
pub fn package_name(version: &str, arch: &str) -> String {
    format!("terrane-{version}-linux-{arch}")
}

/// Fills `stage` (which must not exist) with the binaries from `bin_dir` and the share data.
pub fn fill(root: &Path, bin_dir: &Path, stage: &Path) -> Result<(), String> {
    if stage.exists() {
        return Err(format!("{} exists already", stage.display()));
    }
    for name in BINARIES {
        copy_file(&bin_dir.join(name), &stage.join("bin").join(name))?;
        strip_debug_info(&stage.join("bin").join(name));
    }
    for dir in ASSET_DIRS {
        copy_dir(&root.join(dir), &stage.join(dir))?;
    }
    for (from, to) in COPIED_FILES {
        copy_file(&root.join(from), &stage.join(to))?;
    }
    for exe in EXECUTABLES {
        make_executable(&stage.join(exe))?;
    }
    Ok(())
}

/// Writes `<parent of stage>/<stage name>.tar.gz` and returns its path.
pub fn write_tar_gz(stage: &Path, mtime_unix: u64) -> Result<PathBuf, String> {
    let parent = stage.parent().ok_or("stage folder has no parent")?;
    let name = stage
        .file_name()
        .ok_or("stage folder has no name")?
        .to_string_lossy()
        .into_owned();
    let archive = parent.join(format!("{name}.tar.gz"));
    let status = Command::new("tar")
        .current_dir(parent)
        .args(["--sort=name", "--owner=0", "--group=0", "--numeric-owner"])
        .arg(format!("--mtime=@{mtime_unix}"))
        .args(["--use-compress-program=gzip -n -9", "-cf"])
        .arg(&archive)
        .arg(&name)
        .status()
        .map_err(|e| format!("cannot run tar: {e}"))?;
    if !status.success() {
        return Err(format!("tar failed for {}", archive.display()));
    }
    Ok(archive)
}

/// Writes `<archive>.sha256` in the format of `sha256sum` (when the tool exists).
pub fn write_checksum(archive: &Path) -> Option<PathBuf> {
    let dir = archive.parent()?;
    let name = archive.file_name()?;
    let out = Command::new("sha256sum")
        .current_dir(dir)
        .arg(name)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = dir.join(format!("{}.sha256", name.to_string_lossy()));
    fs::write(&path, &out.stdout).ok()?;
    Some(path)
}

/// The total size of the files under `dir`, in bytes.
pub fn dir_size(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| {
            let p = e.path();
            if p.is_dir() {
                dir_size(&p)
            } else {
                e.metadata().map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}

/// Removes debug info (keeps the symbol names, so a panic backtrace still names functions).
/// Best effort: without `strip` the binary stays as built.
fn strip_debug_info(binary: &Path) {
    let stripped = Command::new("strip")
        .arg("--strip-debug")
        .arg(binary)
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !stripped {
        eprintln!(
            "package: strip not available; {} keeps its debug info",
            binary.display()
        );
    }
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| format!("copy {}: {e}", from.display()))
}

/// Copies a folder tree (files and folders only; links are followed).
fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let entries = fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        let target = to.join(path.file_name().unwrap_or_default());
        if path.is_dir() {
            copy_dir(&path, &target)?;
        } else {
            copy_file(&path, &target)?;
        }
    }
    Ok(())
}

fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    /// rwxr-xr-x.
    const EXECUTABLE_MODE: u32 = 0o755;
    fs::set_permissions(path, fs::Permissions::from_mode(EXECUTABLE_MODE))
        .map_err(|e| format!("chmod {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_name_carries_version_and_arch() {
        assert_eq!(
            package_name("0.1.0", "x86_64"),
            "terrane-0.1.0-linux-x86_64"
        );
    }

    /// A fake workspace with every file the stage copies, and fake binaries.
    fn fake_workspace(root: &Path) -> PathBuf {
        for dir in ASSET_DIRS {
            fs::create_dir_all(root.join(dir).join("sub")).unwrap();
            fs::write(root.join(dir).join("sub/a.terrane"), "{}").unwrap();
        }
        for (from, _) in COPIED_FILES {
            let p = root.join(from);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "text").unwrap();
        }
        let bin = root.join("release");
        fs::create_dir_all(&bin).unwrap();
        for b in BINARIES {
            fs::write(bin.join(b), "not an ELF file").unwrap();
        }
        bin
    }

    #[test]
    fn fill_lays_out_binaries_assets_and_docs_and_tar_round_trips() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_workspace(dir.path());
        let stage = dir.path().join("out").join(package_name("0.1.0", "x86_64"));
        fill(dir.path(), &bin, &stage).unwrap();
        assert!(stage.join("assets/templates/sub/a.terrane").is_file());
        // the tour of all nodes opens its project from here
        assert!(stage.join("assets/tour/sub/a.terrane").is_file());
        assert!(stage.join("share/applications/terrane.desktop").is_file());
        let mode = fs::metadata(stage.join("bin/terrane-app"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
        assert!(fill(dir.path(), &bin, &stage).is_err(), "stage must be new");

        let archive = write_tar_gz(&stage, 0).unwrap();
        let listing = Command::new("tar")
            .arg("-tzf")
            .arg(&archive)
            .output()
            .unwrap();
        let listing = String::from_utf8_lossy(&listing.stdout);
        assert!(listing.contains("terrane-0.1.0-linux-x86_64/bin/terrane-app"));
        assert!(listing.contains("terrane-0.1.0-linux-x86_64/install.sh"));
        assert!(dir_size(&stage) > 0);
    }
}
