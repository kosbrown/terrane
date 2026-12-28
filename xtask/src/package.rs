//! `cargo xtask package`: the Linux tar.gz of Terrane (package D1, plan section 6).
//!
//! Steps: build the release binaries of `terrane` (CLI, feature `gpu`) and `terrane-app`;
//! check that they link only to glibc, X11/Wayland and the Vulkan loader ([`libs`]); lay out
//! the package folder ([`stage`]) with the share data, the menu entry, `install.sh`, the
//! README, the licence files ([`third_party`]) and the Blender add-on zip ([`addon`]); write
//! a reproducible tar.gz and its SHA-256. The AppImage is a separate, best-effort script:
//! `packaging/appimage.sh`.
//!
//! ```text
//! cargo xtask package [--no-build] [--out <dir>]   build, check, stage, archive
//! cargo xtask package --third-party                write THIRD-PARTY.md only
//! ```
//!
//! The binaries come from `$CARGO_TARGET_DIR/release` (default `target/release`). The output
//! folder defaults to `$CARGO_TARGET_DIR/package`.

mod addon;
mod libs;
mod stage;
mod third_party;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Options of `cargo xtask package`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opts {
    /// Use the binaries already in the release folder.
    pub no_build: bool,
    /// Where the package folder and archive go.
    pub out: Option<PathBuf>,
    /// Only regenerate `THIRD-PARTY.md` in the workspace.
    pub third_party_only: bool,
}

impl Opts {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut opts = Opts::default();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--no-build" => opts.no_build = true,
                "--third-party" => opts.third_party_only = true,
                "--out" => {
                    let dir = it.next().ok_or("--out needs a folder")?;
                    opts.out = Some(PathBuf::from(dir));
                }
                other => return Err(format!("package: unknown argument `{other}`")),
            }
        }
        Ok(opts)
    }
}

pub fn run(args: &[String]) -> Result<(), String> {
    let opts = Opts::parse(args)?;
    let root = crate::root();
    if opts.third_party_only {
        return write_third_party(&root);
    }
    let target = target_dir(&root);
    if !opts.no_build {
        build_release(&root)?;
    }
    let bin_dir = target.join("release");
    let glibc = check_libraries(&bin_dir)?;
    let crates = third_party::crates(&root)?;
    write_third_party_file(&root, &crates)?;
    let out = opts.out.unwrap_or_else(|| target.join("package"));
    let version = workspace_version(&root)?;
    let stage_dir = out.join(stage::package_name(&version, std::env::consts::ARCH));
    remove_old_package(&stage_dir)?;
    stage::fill(&root, &bin_dir, &stage_dir)?;
    let without_licence_file =
        third_party::copy_licence_files(&root, &crates, &stage_dir.join("licenses"))?;
    let mtime = last_commit_time(&root);
    let addon_zip = addon::add_to_stage(&root, &stage_dir, &version, mtime)?;
    let archive = stage::write_tar_gz(&stage_dir, mtime)?;
    let checksum = stage::write_checksum(&archive);
    print_summary(&Summary {
        stage: &stage_dir,
        archive: &archive,
        checksum: checksum.as_deref(),
        glibc,
        crates: crates.len(),
        without_licence_file: &without_licence_file,
        addon_zip: &addon_zip,
    });
    Ok(())
}

/// What the package run prints at the end.
struct Summary<'a> {
    stage: &'a Path,
    archive: &'a Path,
    checksum: Option<&'a Path>,
    glibc: Option<(u32, u32)>,
    crates: usize,
    without_licence_file: &'a [String],
    addon_zip: &'a Path,
}

fn print_summary(s: &Summary) {
    /// Bytes in a MiB.
    const MIB: f64 = 1024.0 * 1024.0;
    let archive_bytes = fs::metadata(s.archive).map(|m| m.len()).unwrap_or(0);
    println!("package: {}", s.archive.display());
    println!(
        "package: archive {:.1} MiB, unpacked {:.1} MiB",
        archive_bytes as f64 / MIB,
        stage::dir_size(s.stage) as f64 / MIB
    );
    if let Some(c) = s.checksum {
        println!("package: checksum {}", c.display());
    }
    println!(
        "package: Blender add-on (GPL-3.0-or-later) {}",
        s.addon_zip
            .strip_prefix(s.stage)
            .unwrap_or(s.addon_zip)
            .display()
    );
    if let Some((major, minor)) = s.glibc {
        println!("package: needs glibc {major}.{minor} or newer");
    }
    println!(
        "package: {} third-party crates; {} have no licence file in their source (a note is written): {}",
        s.crates,
        s.without_licence_file.len(),
        s.without_licence_file.join(", ")
    );
}

/// `cargo xtask package --third-party`: regenerates `THIRD-PARTY.md`.
fn write_third_party(root: &Path) -> Result<(), String> {
    let crates = third_party::crates(root)?;
    write_third_party_file(root, &crates)?;
    println!("package: THIRD-PARTY.md lists {} crates", crates.len());
    Ok(())
}

fn write_third_party_file(root: &Path, crates: &[third_party::Crate]) -> Result<(), String> {
    let path = root.join("THIRD-PARTY.md");
    fs::write(&path, third_party::render_markdown(crates))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The cargo target folder: `$CARGO_TARGET_DIR` (relative to the root) or `<root>/target`.
fn target_dir(root: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => root.join(dir),
        None => root.join("target"),
    }
}

/// `cargo build --release` of the two binaries (default features: the CLI has `gpu`).
fn build_release(root: &Path) -> Result<(), String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(root)
        .args(["build", "--release", "--locked"])
        .args(["-p", "terrane-cli", "--bin", "terrane"])
        .args(["-p", "terrane-app", "--bin", "terrane-app"])
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("cargo build --release failed".into())
    }
}

/// Checks both binaries' libraries; returns the highest glibc version either needs.
fn check_libraries(bin_dir: &Path) -> Result<Option<(u32, u32)>, String> {
    let mut highest = None;
    for name in stage::BINARIES {
        let report = libs::check_binary(&bin_dir.join(name))?;
        let names: Vec<&str> = report.libs.iter().map(|l| l.name.as_str()).collect();
        println!("package: {name} links {}", names.join(", "));
        highest = highest.max(report.glibc);
    }
    Ok(highest)
}

/// The workspace version (of the `terrane-cli` manifest, which inherits it).
fn workspace_version(root: &Path) -> Result<String, String> {
    let text = fs::read_to_string(root.join("Cargo.toml")).map_err(|e| e.to_string())?;
    version_in_manifest(&text).ok_or_else(|| "no version in [workspace.package]".into())
}

/// The `version = "..."` line of the `[workspace.package]` table.
fn version_in_manifest(text: &str) -> Option<String> {
    let table = text.split("[workspace.package]").nth(1)?;
    let table = table.split("\n[").next()?;
    table.lines().find_map(|line| {
        let value = line.trim().strip_prefix("version")?.trim_start();
        let value = value.strip_prefix('=')?.trim();
        Some(value.trim_matches('"').to_string())
    })
}

/// A package folder of an earlier run is removed (only a folder whose name starts with
/// `terrane-` and holds `bin/terrane`, to never delete a wrong path given with `--out`).
fn remove_old_package(stage_dir: &Path) -> Result<(), String> {
    if !stage_dir.exists() {
        return Ok(());
    }
    if !stage_dir.join("bin").join("terrane").is_file() {
        return Err(format!(
            "{} exists and is not a Terrane package; remove it first",
            stage_dir.display()
        ));
    }
    fs::remove_dir_all(stage_dir).map_err(|e| format!("{}: {e}", stage_dir.display()))
}

/// The commit time of HEAD (the archive's fixed modification time), else 0.
fn last_commit_time(root: &Path) -> u64 {
    Command::new("git")
        .current_dir(root)
        .args(["log", "-1", "--format=%ct"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn options_parse_flags_and_the_out_folder() {
        let o = Opts::parse(&args(&["--no-build", "--out", "/tmp/p"])).unwrap();
        assert!(o.no_build && !o.third_party_only);
        assert_eq!(o.out, Some(PathBuf::from("/tmp/p")));
        assert!(
            Opts::parse(&args(&["--third-party"]))
                .unwrap()
                .third_party_only
        );
        assert!(Opts::parse(&args(&["--out"])).is_err());
        assert!(Opts::parse(&args(&["--fast"])).is_err());
    }

    /// A program built from the source shows the version of Cargo.toml, so that must be the
    /// newest one of CHANGELOG.md. `packaging/set-version.sh` writes all these places.
    #[test]
    fn the_source_has_the_newest_version_of_the_changelog() {
        let root = crate::root();
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
        let log = read("CHANGELOG.md");
        let newest = log
            .lines()
            .filter_map(|l| l.strip_prefix("## "))
            .filter_map(|l| l.split_whitespace().next())
            .find(|v| v.starts_with(|c: char| c.is_ascii_digit()))
            .unwrap();
        let fix = format!("run packaging/set-version.sh {newest}");
        assert_eq!(env!("CARGO_PKG_VERSION"), newest, "{fix}");
        let numbers = newest.split('-').next().unwrap().replace('.', ", ");
        let addon = read("tools/blender-addon/terrane_live_link/__init__.py");
        assert!(
            addon.contains(&format!("\"version\": ({numbers}),")),
            "{fix}"
        );
        let package = format!("terrane-{newest}-linux-x86_64.tar.gz");
        assert!(read("README.md").contains(&package), "{fix}");
    }

    #[test]
    fn the_version_comes_from_the_workspace_package_table() {
        let text = "[workspace]\nmembers = []\n\n[workspace.package]\nedition = \"2024\"\n\
                    version = \"0.4.2\"\n\n[workspace.dependencies]\nversion = \"9\"\n";
        assert_eq!(version_in_manifest(text).as_deref(), Some("0.4.2"));
        assert_eq!(version_in_manifest("[package]\nversion = \"1\"\n"), None);
    }

    /// The names of this command (its flags and files) have an approved row in `docs/names.md`
    /// (the user approved all M4 names, `docs/dev/m4/names-approval.md`).
    #[test]
    fn the_package_names_are_approved_in_names_md() {
        let names = fs::read_to_string(crate::root().join("docs/names.md")).unwrap();
        let row = names
            .lines()
            .find(|l| l.starts_with("| Linux package (new) |"))
            .expect("docs/names.md has the Linux package row");
        for flag in ["--no-build", "--out", "--third-party", "--uninstall"] {
            assert!(row.contains(&format!("`{flag}`")), "row names {flag}");
        }
        assert!(
            row.trim_end().ends_with("| approved |"),
            "row is approved: {row}"
        );
    }

    #[test]
    fn the_real_workspace_has_a_version() {
        assert!(!workspace_version(&crate::root()).unwrap().is_empty());
    }

    /// install.sh writes a menu entry whose `Exec` names the package folder exactly, quoted by
    /// the Desktop Entry rules, also for a folder with characters special to sed or the spec.
    #[test]
    fn install_sh_quotes_any_folder_name_in_the_menu_entry() {
        let root = crate::root();
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir
            .path()
            .join(r#"R&D|x "q" $v `c` 50% b\s"#)
            .join("terrane");
        let home = dir.path().join("home");
        fs::create_dir_all(pkg.join("share/applications")).unwrap();
        fs::create_dir_all(pkg.join("share/icons/hicolor/scalable/apps")).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::copy(root.join("packaging/install.sh"), pkg.join("install.sh")).unwrap();
        fs::copy(
            root.join("packaging/terrane.desktop"),
            pkg.join("share/applications/terrane.desktop"),
        )
        .unwrap();
        fs::copy(
            root.join("packaging/terrane.svg"),
            pkg.join("share/icons/hicolor/scalable/apps/terrane.svg"),
        )
        .unwrap();
        let status = Command::new("sh")
            .arg(pkg.join("install.sh"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let entry =
            fs::read_to_string(home.join(".local/share/applications/terrane.desktop")).unwrap();
        let exec = entry.lines().find(|l| l.starts_with("Exec=")).unwrap();
        let want = format!(
            "Exec=\"{}\" %f",
            desktop_quoted(&format!("{}/bin/terrane-app", pkg.display()))
        );
        assert_eq!(exec, want);
        assert!(home.join(".local/bin/terrane-app").is_symlink());
    }

    /// The Desktop Entry quoting of one argument, as written in the file: `"`, `` ` ``, `$`
    /// and `\` get a backslash (quoting rule), then every backslash is doubled (string
    /// escapes), and `%` becomes `%%`.
    fn desktop_quoted(arg: &str) -> String {
        let mut quoted = String::new();
        for c in arg.chars() {
            match c {
                '"' | '`' | '$' => {
                    quoted.push_str(r"\\");
                    quoted.push(c);
                }
                '\\' => quoted.push_str(r"\\\\"),
                '%' => quoted.push_str("%%"),
                _ => quoted.push(c),
            }
        }
        quoted
    }

    #[test]
    fn a_folder_that_is_not_a_package_is_never_removed() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("terrane-0.1.0-linux-x86_64");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("notes.txt"), "keep").unwrap();
        assert!(remove_old_package(&other).is_err());
        assert!(other.join("notes.txt").is_file());
        fs::create_dir_all(other.join("bin")).unwrap();
        fs::write(other.join("bin/terrane"), "").unwrap();
        remove_old_package(&other).unwrap();
        assert!(!other.exists());
    }
}
