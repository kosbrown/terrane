//! Unpacks a release package (`.tar.gz`) into an empty folder of ours, and nothing outside it.
//!
//! Refused as a whole: absolute paths, `..`, anything outside the one top folder, a link that
//! can lead out of it, a file under a link, a name that comes twice, devices and hard links, and
//! an archive with too many entries or bytes. Links are made last, so no file is written through
//! one. Modes become 0755 or 0644.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, symlink};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use tar::{Archive, EntryType};

use super::source::{Failure, Progress, Reason, Stop};

/// Most entries of a package (1.0.0 has about 300).
const MAX_ENTRIES: usize = 50_000;
/// Most unpacked bytes (1.0.0 has 98 MiB).
const MAX_BYTES: u64 = 4 << 30;

/// The failure for every archive that is refused.
pub fn bad_package() -> Failure {
    Reason::Damaged.because("the package is not valid")
}

/// Unpack `archive`, whose entries are all in the folder `top`, into the folder `into`.
pub fn unpack(archive: &Path, into: &Path, top: &str, progress: &Progress) -> Result<(), Stop> {
    let bad = |_: io::Error| Stop::from(bad_package());
    let file = File::open(archive).map_err(bad)?;
    let mut tar = Archive::new(GzDecoder::new(BufReader::new(file)));
    let mut left = MAX_BYTES;
    let mut links: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut names = BTreeSet::new();
    for entry in tar.entries().map_err(bad)? {
        progress.check()?;
        let mut entry = entry.map_err(bad)?;
        let path = safe_path(&entry.path().map_err(bad)?, top).ok_or_else(bad_package)?;
        if !names.insert(path.clone()) || names.len() > MAX_ENTRIES {
            return Err(bad_package().into());
        }
        let to = into.join(&path);
        match entry.header().entry_type() {
            EntryType::Directory => fs::create_dir_all(&to).map_err(write_error)?,
            EntryType::Regular => {
                let mode = entry.header().mode().map_err(bad)?;
                left = left.checked_sub(entry.size()).ok_or_else(bad_package)?;
                write_file(&mut entry, &to, mode & 0o111 != 0)?;
            }
            EntryType::Symlink => {
                let target = entry
                    .link_name()
                    .map_err(bad)?
                    .ok_or_else(bad_package)?
                    .into_owned();
                if !link_stays_inside(&path, &target) {
                    return Err(bad_package().into());
                }
                links.push((path, target));
            }
            _ => return Err(bad_package().into()),
        }
    }
    let under_a_link = |p: &PathBuf| links.iter().any(|(l, _)| p != l && p.starts_with(l));
    if names.iter().any(under_a_link) {
        return Err(bad_package().into());
    }
    for (path, target) in &links {
        let at = into.join(path);
        create_parent(&at)?;
        symlink(target, &at).map_err(write_error)?;
    }
    Ok(())
}

/// `path` when it is plain (names only) and in the folder `top`.
fn safe_path(path: &Path, top: &str) -> Option<PathBuf> {
    let plain: PathBuf = path
        .components()
        .map(|c| match c {
            Component::Normal(n) => Some(n),
            _ => None,
        })
        .collect::<Option<_>>()?;
    plain.starts_with(top).then_some(plain)
}

/// Whether a link at `path` (in its top folder) to `target` cannot lead out of the top folder:
/// relative, `..` only at the start and not past the top folder. A `..` after a name could
/// leave through another link.
fn link_stays_inside(path: &Path, target: &Path) -> bool {
    // folders between the top folder and the link
    let Some(depth) = path.components().count().checked_sub(2) else {
        return false; // the top folder itself
    };
    let ups = target
        .components()
        .take_while(|c| *c == Component::ParentDir)
        .count();
    ups <= depth
        && target
            .components()
            .skip(ups)
            .all(|c| matches!(c, Component::Normal(_)))
}

fn create_parent(path: &Path) -> Result<(), Stop> {
    match path.parent() {
        Some(dir) => fs::create_dir_all(dir).map_err(write_error),
        None => Err(bad_package().into()),
    }
}

fn write_file(from: &mut impl Read, to: &Path, executable: bool) -> Result<(), Stop> {
    create_parent(to)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(if executable { 0o755 } else { 0o644 })
        .open(to)
        .map_err(write_error)?;
    let mut buffer = vec![0u8; 64 << 10];
    loop {
        // a read error is a damaged archive, a write error is the disk
        let n = from
            .read(&mut buffer)
            .map_err(|_| Stop::from(bad_package()))?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n]).map_err(write_error)?;
    }
    file.sync_all().map_err(write_error)
}

/// The failure for a write that failed. That the disk is full comes in the system's own words.
pub fn write_error(e: io::Error) -> Stop {
    let reason = match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Reason::System(e.to_string()),
        _ => Reason::CannotWrite,
    };
    reason.because(e.to_string()).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::testing::{Entry, tar_gz};
    use std::os::unix::fs::PermissionsExt;

    fn run(entries: &[Entry<'_>]) -> (tempfile::TempDir, Result<(), Stop>) {
        let d = tempfile::tempdir().unwrap();
        let archive = d.path().join("p.tar.gz");
        fs::write(&archive, tar_gz(entries)).unwrap();
        let into = d.path().join("a/into");
        fs::create_dir_all(&into).unwrap();
        let r = unpack(&archive, &into, "t", &Progress::default());
        (d, r)
    }

    #[test]
    fn a_good_package_keeps_files_modes_and_inner_links() {
        let (d, r) = run(&[
            Entry::Dir("t/"),
            Entry::File("t/bin/x", b"run", 0o4777),
            Entry::File("t/README", b"text", 0o600),
            Entry::Link("t/bin/y", "x"),
            Entry::Link("t/share/z", "../README"),
        ]);
        r.unwrap();
        let t = d.path().join("a/into/t");
        let mode = |p: &str| fs::metadata(t.join(p)).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode("bin/x"), 0o755, "no set-user-id bit");
        assert_eq!(mode("README"), 0o644);
        assert_eq!(fs::read(t.join("bin/y")).unwrap(), b"run");
        assert_eq!(fs::read(t.join("share/z")).unwrap(), b"text");
    }

    #[test]
    fn unsafe_packages_are_refused_and_write_nothing_outside() {
        let cases: &[(&str, &[Entry<'_>])] = &[
            ("absolute", &[Entry::File("/t/x", b"", 0o644)]),
            ("parent", &[Entry::File("t/../../x", b"", 0o644)]),
            ("parent at the start", &[Entry::File("../x", b"", 0o644)]),
            ("other folder", &[Entry::File("other/x", b"", 0o644)]),
            ("absolute link", &[Entry::Link("t/l", "/etc/passwd")]),
            ("top folder is a link", &[Entry::Link("t", "x")]),
            ("link out", &[Entry::Link("t/l", "../x")]),
            ("deep link out", &[Entry::Link("t/a/l", "../../x")]),
            (
                "link out through a link",
                &[Entry::Link("t/d/up", ".."), Entry::Link("t/l", "d/up/../x")],
            ),
            (
                "file under a link",
                &[Entry::Link("t/l", "d"), Entry::File("t/l/x", b"", 0o644)],
            ),
            (
                "link over a file's folder",
                &[Entry::File("t/l/x", b"", 0o644), Entry::Link("t/l", "d")],
            ),
            (
                "twice",
                &[
                    Entry::File("t/x", b"1", 0o644),
                    Entry::File("t/x", b"2", 0o644),
                ],
            ),
            ("hard link", &[Entry::HardLink("t/l", "t/x")]),
        ];
        for (name, entries) in cases {
            let (d, r) = run(entries);
            assert_eq!(r, Err(bad_package().into()), "{name}");
            let mut outside: Vec<_> = fs::read_dir(d.path())
                .unwrap()
                .chain(fs::read_dir(d.path().join("a")).unwrap())
                .map(|e| e.unwrap().file_name())
                .collect();
            outside.sort();
            assert_eq!(outside, ["a", "into", "p.tar.gz"], "{name}");
        }
    }

    #[test]
    fn a_damaged_archive_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let archive = d.path().join("p.tar.gz");
        let into = d.path().join("into");
        // not compressible, so half of the archive is half of the file
        let noise: Vec<u8> = (0u32..60_000)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        let whole = tar_gz(&[Entry::File("t/x", &noise, 0o644)]);
        for bytes in [&whole[..whole.len() / 2], b"no archive"] {
            let _ = fs::remove_dir_all(&into);
            fs::create_dir(&into).unwrap();
            fs::write(&archive, bytes).unwrap();
            assert_eq!(
                unpack(&archive, &into, "t", &Progress::default()),
                Err(bad_package().into())
            );
        }
    }

    #[test]
    fn a_full_disk_is_named() {
        assert_eq!(
            write_error(io::ErrorKind::StorageFull.into()),
            Reason::System("no storage space".into())
                .because("no storage space")
                .into()
        );
        assert_eq!(
            write_error(io::ErrorKind::PermissionDenied.into()),
            Reason::CannotWrite.because("permission denied").into()
        );
    }
}
