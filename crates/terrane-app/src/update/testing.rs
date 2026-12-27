//! Small stand-ins for the update's tests: GitHub's answer, programs and packages.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use flate2::{Compression, write::GzEncoder};
use tar::{Builder, EntryType, Header};

/// GitHub's description of the release `version` with these files (name, size).
pub fn answer(version: &str, files: &[(&str, u64)]) -> Vec<u8> {
    let base = "https://github.com/kosbrown/terrane/releases";
    let assets: Vec<_> = files
        .iter()
        .map(|(name, size)| {
            serde_json::json!({
                "name": name,
                "size": size,
                "browser_download_url": format!("{base}/download/v{version}/{name}"),
            })
        })
        .collect();
    serde_json::json!({
        "tag_name": format!("v{version}"),
        "html_url": format!("{base}/tag/v{version}"),
        "draft": false,
        "prerelease": false,
        "body": "text that is not read",
        "assets": assets,
    })
    .to_string()
    .into_bytes()
}

/// The shell program `body` as `dir/name`. Another process writes it: a file that this process
/// has open for writing could reach a child of another test, and then it cannot be started.
pub fn program(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    let status = std::process::Command::new("/bin/sh")
        .args(["-c", "printf '#!/bin/sh\n%s' \"$1\" > \"$2\"", "sh", body])
        .arg(&path)
        .status();
    assert!(status.unwrap().success());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// An archive entry. The paths go into the archive as they are, safe or not.
#[derive(Clone, Copy, Debug)]
pub enum Entry<'a> {
    Dir(&'a str),
    /// Path, bytes, mode.
    File(&'a str, &'a [u8], u32),
    /// Path, target.
    Link(&'a str, &'a str),
    HardLink(&'a str, &'a str),
}

/// A `.tar.gz` with these entries.
pub fn tar_gz(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut tar = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for e in entries {
        let (path, kind, data, mode, target) = match *e {
            Entry::Dir(p) => (p, EntryType::Directory, &b""[..], 0o755, ""),
            Entry::File(p, data, mode) => (p, EntryType::Regular, data, mode, ""),
            Entry::Link(p, to) => (p, EntryType::Symlink, &b""[..], 0o777, to),
            Entry::HardLink(p, to) => (p, EntryType::Link, &b""[..], 0o644, to),
        };
        let mut h = Header::new_gnu();
        // not `set_path`: that refuses the unsafe paths the tests need
        h.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
        h.as_old_mut().linkname[..target.len()].copy_from_slice(target.as_bytes());
        h.set_entry_type(kind);
        h.set_mode(mode);
        h.set_size(data.len() as u64);
        h.set_cksum();
        tar.append(&h, data).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

/// The smallest folder that counts as a Terrane package, with the real `install.sh`.
pub struct FakePackage {
    paths: [String; 6],
    program: String,
    pub install_sh: String,
}

/// The package folder `name` whose programs say that they are `version`.
pub fn package(name: &str, version: &str) -> FakePackage {
    FakePackage {
        paths: [
            "bin/terrane",
            "bin/terrane-app",
            "install.sh",
            "share/applications/terrane.desktop",
            "share/icons/hicolor/scalable/apps/terrane.svg",
            "assets/templates/",
        ]
        .map(|p| format!("{name}/{p}")),
        program: format!("#!/bin/sh\necho terrane {version}\n"),
        install_sh: include_str!("../../../../packaging/install.sh").into(),
    }
}

impl FakePackage {
    pub fn entries(&self) -> [Entry<'_>; 6] {
        let desktop = include_bytes!("../../../../packaging/terrane.desktop");
        let [cli, app, install, entry, icon, templates] = &self.paths;
        [
            Entry::File(cli, self.program.as_bytes(), 0o755),
            Entry::File(app, self.program.as_bytes(), 0o755),
            Entry::File(install, self.install_sh.as_bytes(), 0o755),
            Entry::File(entry, desktop, 0o644),
            Entry::File(icon, b"<svg/>", 0o644),
            Entry::Dir(templates),
        ]
    }
}
