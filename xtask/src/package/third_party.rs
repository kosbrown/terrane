//! The third-party list of the package: `THIRD-PARTY.md` and the `licenses/` folder.
//!
//! The Rust crates come from `cargo metadata --filter-platform <host triple>`: every package
//! reached from the two shipped binaries (`terrane-cli`, `terrane-app`) through normal
//! dependencies (dev and build dependencies are not shipped). Workspace crates are Terrane's
//! own and are left out. Feature unification can list a crate that one binary does not use;
//! listing one too many is harmless, one too few is not.
//!
//! The licence files of each crate (`LICENSE*`, `LICENCE*`, `COPYING*`, `NOTICE*`,
//! `COPYRIGHT*` in the crate's source folder) are copied into
//! `licenses/crates/<name>-<version>/`, because MIT, BSD and Apache-2.0 ask that the notice
//! travels with the binary; [`NESTED_LICENCE_FILES`] names those deeper in a crate. The bundled fonts and icons are listed by hand in [`ASSETS`].

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// The workspace packages whose binaries the tar.gz ships.
pub const SHIPPED_PACKAGES: &[&str] = &["terrane-cli", "terrane-app"];

/// File name starts (upper case) that mark a licence or notice file in a crate.
const LICENCE_FILE_PREFIXES: &[&str] = &["LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT"];

/// Licence files below a crate's top folder, by crate name: code of another author that the
/// crate holds a copy of.
const NESTED_LICENCE_FILES: &[(&str, &str)] = &[(
    "rfd",
    "src/backend/xdg_desktop_portal/window_identifier/LICENSE",
)];

/// A bundled asset that is not a crate: fonts and icons compiled into `terrane-ui-kit`.
pub struct BundledAsset {
    pub name: &'static str,
    pub licence: &'static str,
    pub source: &'static str,
    /// The licence file, relative to the workspace root.
    pub licence_file: &'static str,
}

/// The fonts and icons of `assets/` (see `assets/fonts/README.md`).
pub const ASSETS: &[BundledAsset] = &[
    BundledAsset {
        name: "Inter (font, regular, medium, semibold)",
        licence: "OFL-1.1",
        source: "https://github.com/rsms/inter",
        licence_file: "assets/fonts/LICENSE-Inter.txt",
    },
    BundledAsset {
        name: "JetBrains Mono (font, regular)",
        licence: "OFL-1.1",
        source: "https://github.com/JetBrains/JetBrainsMono",
        licence_file: "assets/fonts/LICENSE-JetBrainsMono.txt",
    },
    BundledAsset {
        name: "Lucide (icons)",
        licence: "ISC",
        source: "https://lucide.dev",
        licence_file: "assets/icons/lucide/LICENSE",
    },
];

/// One third-party crate.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Crate {
    pub name: String,
    pub version: String,
    pub licence: String,
    pub repository: String,
    /// The crate's source folder (where its licence files are).
    pub dir: PathBuf,
}

/// Runs `cargo metadata` for the host platform, offline, and returns the shipped crates.
pub fn crates(root: &Path) -> Result<Vec<Crate>, String> {
    let triple = host_triple()?;
    let out = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["metadata", "--format-version", "1", "--locked", "--offline"])
        .args(["--filter-platform", &triple])
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot run cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let meta: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("cargo metadata: bad JSON: {e}"))?;
    shipped_crates(&meta)
}

/// The third-party crates reached from [`SHIPPED_PACKAGES`] by normal dependencies, sorted by
/// name and version.
pub fn shipped_crates(meta: &Value) -> Result<Vec<Crate>, String> {
    let packages = meta["packages"]
        .as_array()
        .ok_or("cargo metadata: no packages")?;
    let by_id: BTreeMap<&str, &Value> = packages
        .iter()
        .filter_map(|p| Some((p["id"].as_str()?, p)))
        .collect();
    let roots: Vec<&str> = packages
        .iter()
        .filter(|p| p["source"].is_null())
        .filter(|p| SHIPPED_PACKAGES.contains(&p["name"].as_str().unwrap_or("")))
        .filter_map(|p| p["id"].as_str())
        .collect();
    if roots.len() != SHIPPED_PACKAGES.len() {
        return Err("cargo metadata: terrane-cli or terrane-app is missing".into());
    }
    let reached = normal_closure(meta, &roots)?;
    let mut out: Vec<Crate> = reached
        .iter()
        .filter_map(|id| by_id.get(id.as_str()))
        .filter(|p| !p["source"].is_null())
        .map(|p| crate_of(p))
        .collect();
    out.sort();
    Ok(out)
}

/// The package ids reached from `roots` through dependencies of kind "normal".
fn normal_closure(meta: &Value, roots: &[&str]) -> Result<BTreeSet<String>, String> {
    let nodes = meta["resolve"]["nodes"]
        .as_array()
        .ok_or("cargo metadata: no resolve graph")?;
    let deps_of: BTreeMap<&str, Vec<&str>> = nodes
        .iter()
        .filter_map(|n| Some((n["id"].as_str()?, normal_deps(n))))
        .collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut todo: Vec<&str> = roots.to_vec();
    while let Some(id) = todo.pop() {
        if !seen.insert(id.to_string()) {
            continue;
        }
        todo.extend(deps_of.get(id).into_iter().flatten().copied());
    }
    Ok(seen)
}

/// The dependency ids of one resolve node that are used as normal (shipped) dependencies.
fn normal_deps(node: &Value) -> Vec<&str> {
    node["deps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| {
            d["dep_kinds"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|k| k["kind"].is_null())
        })
        .filter_map(|d| d["pkg"].as_str())
        .collect()
}

/// A [`Crate`] from one `packages` entry of cargo metadata.
fn crate_of(p: &Value) -> Crate {
    let text = |key: &str| p[key].as_str().unwrap_or("").to_string();
    let licence = match p["license"].as_str() {
        Some(l) => l.to_string(),
        None if !p["license_file"].is_null() => "see licence file".into(),
        None => "not stated".into(),
    };
    let dir = Path::new(p["manifest_path"].as_str().unwrap_or(""))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    Crate {
        name: text("name"),
        version: text("version"),
        licence,
        repository: text("repository"),
        dir,
    }
}

/// The licence and notice files in a crate's source folder, sorted.
pub fn licence_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && is_licence_file_name(p))
        .collect();
    files.sort();
    files
}

/// The files of [`NESTED_LICENCE_FILES`] for this crate; an error when a new version moved one.
fn nested_licence_files(c: &Crate) -> Result<Vec<PathBuf>, String> {
    NESTED_LICENCE_FILES
        .iter()
        .filter(|(name, _)| *name == c.name)
        .map(|(_, file)| {
            let path = c.dir.join(file);
            if path.is_file() {
                Ok(path)
            } else {
                Err(format!("{}-{}: no licence file {file}", c.name, c.version))
            }
        })
        .collect()
}

/// True for `LICENSE`, `LICENSE-MIT`, `COPYING.txt`, `NOTICE` and the like.
fn is_licence_file_name(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_uppercase())
        .unwrap_or_default();
    LICENCE_FILE_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// Copies every crate's and asset's licence files into `<dest>/crates/<name>-<version>/` and
/// `<dest>/assets/`. A crate without a licence file gets a note instead
/// ([`write_licence_note`]); those crates are returned.
pub fn copy_licence_files(
    root: &Path,
    crates: &[Crate],
    dest: &Path,
) -> Result<Vec<String>, String> {
    let mut without_file = Vec::new();
    for c in crates {
        let mut files = licence_files(&c.dir);
        files.extend(nested_licence_files(c)?);
        let to = dest
            .join("crates")
            .join(format!("{}-{}", c.name, c.version));
        if files.is_empty() {
            without_file.push(format!("{}-{}", c.name, c.version));
            write_licence_note(c, &to)?;
            continue;
        }
        copy_into(&files, &to)?;
    }
    let asset_files: Vec<PathBuf> = ASSETS.iter().map(|a| root.join(a.licence_file)).collect();
    copy_into(&asset_files, &dest.join("assets"))?;
    Ok(without_file)
}

/// For a crate published without a licence file: `LICENSE-NOTE.txt` with its licence
/// expression and where its source and notices are.
fn write_licence_note(c: &Crate, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let text = format!(
        "{} {}\nLicence: {}\nSource: {}\n\nThe published crate holds no licence file. The \
         licence texts of these licences are in the folders of other crates here (for example \
         LICENSE-MIT and LICENSE-APACHE); the copyright notice is in the source repository.\n",
        c.name, c.version, c.licence, c.repository
    );
    let path = to.join("LICENSE-NOTE.txt");
    fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Copies `files` into the folder `to` (created), each under its own file name; files that
/// share a name (two `LICENSE` of different assets) get their parent folder name in front.
fn copy_into(files: &[PathBuf], to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for f in files {
        let name = f.file_name().unwrap_or_default().to_string_lossy();
        let mut target = to.join(name.as_ref());
        if target.exists() {
            let parent = f
                .parent()
                .and_then(Path::file_name)
                .unwrap_or_default()
                .to_string_lossy();
            target = to.join(format!("{parent}-{name}"));
        }
        fs::copy(f, &target).map_err(|e| format!("copy {}: {e}", f.display()))?;
    }
    Ok(())
}

/// The text of `THIRD-PARTY.md` for these crates.
pub fn render_markdown(crates: &[Crate]) -> String {
    let mut s = String::new();
    s.push_str("# Third-party software in Terrane\n\n");
    s.push_str(
        "Terrane itself is proprietary (see [`LICENSE`](LICENSE)). The binaries include the \
         open-source software listed below, under its own licences. The licence and notice \
         files of every entry are in the `licenses/` folder of the tar.gz.\n\n",
    );
    s.push_str(
        "This file is generated by `cargo xtask package --third-party` from `cargo metadata` \
         (normal dependencies of `terrane-cli` and `terrane-app` on Linux); do not edit it by \
         hand.\n\n",
    );
    s.push_str("## Fonts and icons\n\n| Asset | Licence | Source |\n|---|---|---|\n");
    for a in ASSETS {
        s.push_str(&format!("| {} | {} | {} |\n", a.name, a.licence, a.source));
    }
    s.push_str(&format!(
        "\n## Rust crates ({} crates)\n\n### By licence\n\n| Licence | Crates |\n|---|---:|\n",
        crates.len()
    ));
    for (licence, count) in licence_counts(crates) {
        s.push_str(&format!("| {licence} | {count} |\n"));
    }
    s.push_str("\n### All crates\n\n| Crate | Version | Licence | Source |\n|---|---|---|---|\n");
    for c in crates {
        s.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            c.name,
            c.version,
            c.licence.replace('|', "\\|"),
            c.repository
        ));
    }
    s
}

/// How many crates use each licence expression, sorted by count (then by name).
fn licence_counts(crates: &[Crate]) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for c in crates {
        *counts.entry(c.licence.as_str()).or_default() += 1;
    }
    let mut out: Vec<(String, usize)> = counts
        .into_iter()
        .map(|(l, n)| (l.to_string(), n))
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// The host target triple from `rustc -vV`.
fn host_triple() -> Result<String, String> {
    let out = Command::new("rustc")
        .arg("-vV")
        .output()
        .map_err(|e| format!("cannot run rustc -vV: {e}"))?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .map(str::to_string)
        .ok_or_else(|| "rustc -vV printed no host triple".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A workspace of the two binaries and a dev-only test crate, with three registry crates:
    /// `serde` (normal, of terrane-cli), `itoa` (normal, of serde) and `proptest` (dev only).
    fn metadata() -> Value {
        let ws = |name: &str| {
            json!({"id": name, "name": name, "version": "0.1.0",
            "source": null, "license": "LicenseRef-Proprietary", "manifest_path": "/ws/Cargo.toml"})
        };
        let reg = |name: &str, licence: &str| {
            json!({"id": name, "name": name, "version": "1.0.0",
            "source": "registry", "license": licence, "repository": format!("https://x/{name}"),
            "manifest_path": format!("/reg/{name}/Cargo.toml")})
        };
        let dep = |pkg: &str, kind: Value| json!({"pkg": pkg, "dep_kinds": [{"kind": kind}]});
        json!({
            "packages": [ws("terrane-cli"), ws("terrane-app"), reg("serde", "MIT OR Apache-2.0"),
                         reg("itoa", "MIT OR Apache-2.0"), reg("proptest", "MIT")],
            "resolve": {"nodes": [
                {"id": "terrane-cli", "deps": [dep("serde", Value::Null), dep("proptest", json!("dev"))]},
                {"id": "terrane-app", "deps": []},
                {"id": "serde", "deps": [dep("itoa", Value::Null)]},
                {"id": "itoa", "deps": []},
                {"id": "proptest", "deps": []}
            ]}
        })
    }

    #[test]
    fn shipped_crates_follow_normal_dependencies_only() {
        let names: Vec<String> = shipped_crates(&metadata())
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["itoa", "serde"]);
    }

    #[test]
    fn a_missing_shipped_package_is_an_error() {
        let mut meta = metadata();
        meta["packages"].as_array_mut().unwrap().remove(1);
        assert!(shipped_crates(&meta).is_err());
    }

    #[test]
    fn the_markdown_lists_assets_counts_and_every_crate() {
        let crates = shipped_crates(&metadata()).unwrap();
        let md = render_markdown(&crates);
        assert!(md.contains("| Inter (font, regular, medium, semibold) | OFL-1.1 |"));
        assert!(md.contains("| MIT OR Apache-2.0 | 2 |"));
        assert!(md.contains("| serde | 1.0.0 | MIT OR Apache-2.0 | https://x/serde |"));
    }

    #[test]
    fn licence_file_names_are_recognised() {
        for name in [
            "LICENSE",
            "LICENSE-MIT",
            "license.txt",
            "COPYING",
            "NOTICE.md",
        ] {
            assert!(is_licence_file_name(Path::new(name)), "{name}");
        }
        assert!(!is_licence_file_name(Path::new("README.md")));
    }

    #[test]
    fn a_crate_without_a_licence_file_gets_a_note() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        let c = Crate {
            name: "plain".into(),
            version: "1.0.0".into(),
            licence: "MIT".into(),
            repository: "https://x/plain".into(),
            dir: src,
        };
        let dest = dir.path().join("licenses");
        let without = copy_licence_files(&crate::root(), &[c], &dest).unwrap();
        assert_eq!(without, ["plain-1.0.0"]);
        let note = fs::read_to_string(dest.join("crates/plain-1.0.0/LICENSE-NOTE.txt")).unwrap();
        assert!(note.contains("Licence: MIT") && note.contains("https://x/plain"));
        assert!(dest.join("assets/LICENSE-Inter.txt").is_file());
    }

    #[test]
    fn the_second_licence_of_rfd_is_copied() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let nested = src.join(NESTED_LICENCE_FILES[0].1);
        fs::create_dir_all(nested.parent().unwrap()).unwrap();
        fs::write(src.join("LICENSE"), "first").unwrap();
        fs::write(&nested, "second").unwrap();
        let rfd = Crate {
            name: "rfd".into(),
            version: "0.18.0".into(),
            licence: "MIT".into(),
            repository: String::new(),
            dir: src,
        };
        let dest = dir.path().join("licenses");
        copy_licence_files(&crate::root(), std::slice::from_ref(&rfd), &dest).unwrap();
        let read = |n: &str| fs::read_to_string(dest.join("crates/rfd-0.18.0").join(n)).unwrap();
        assert_eq!(read("LICENSE"), "first");
        assert_eq!(read("window_identifier-LICENSE"), "second");
        fs::remove_file(&nested).unwrap();
        let moved = copy_licence_files(&crate::root(), &[rfd], &dest).unwrap_err();
        assert!(moved.contains("no licence file"), "{moved}");
    }

    #[test]
    fn licence_files_are_copied_with_unique_names() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("LICENSE"), "a").unwrap();
        fs::write(b.join("LICENSE"), "b").unwrap();
        let to = dir.path().join("out");
        copy_into(&[a.join("LICENSE"), b.join("LICENSE")], &to).unwrap();
        assert_eq!(fs::read_to_string(to.join("LICENSE")).unwrap(), "a");
        assert_eq!(fs::read_to_string(to.join("b-LICENSE")).unwrap(), "b");
    }
}
