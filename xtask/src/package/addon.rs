//! The Blender add-on in the package: `share/terrane/blender/terrane_live_link-<version>.zip`.
//!
//! The add-on (`tools/blender-addon`) is under GPL-3.0-or-later; the rest of Terrane is
//! proprietary. The zip holds the folder `terrane_live_link/` (Blender's "Install from Disk"
//! needs the folder in the zip) with the add-on's Python files and its `LICENSE`. The licence
//! text also goes to `licenses/blender-addon/LICENSE`.
//!
//! The zip is reproducible: entries sorted by name, stored without compression, one fixed
//! modification time (the last commit's time, as in the tar.gz) and no extra fields.

use std::fs;
use std::path::{Path, PathBuf};

/// The add-on folder in the workspace.
const ADDON_DIR: &str = "tools/blender-addon";
/// The package folder in the workspace and in the zip.
const PACKAGE_DIR: &str = "terrane_live_link";

/// Where the zip goes in the package (relative to the package folder).
pub fn zip_path(version: &str) -> PathBuf {
    PathBuf::from("share/terrane/blender").join(format!("terrane_live_link-{version}.zip"))
}

/// Writes the add-on zip and its licence into `stage`. Returns the path of the zip.
pub fn add_to_stage(
    root: &Path,
    stage: &Path,
    version: &str,
    mtime_unix: u64,
) -> Result<PathBuf, String> {
    let addon = root.join(ADDON_DIR);
    let licence = addon.join("LICENSE");
    let mut entries = Vec::new();
    collect(&addon.join(PACKAGE_DIR), PACKAGE_DIR, &mut entries)?;
    if !entries
        .iter()
        .any(|(n, _)| n == "terrane_live_link/__init__.py")
    {
        return Err(format!("{ADDON_DIR}/{PACKAGE_DIR}/__init__.py is missing"));
    }
    let licence_bytes = fs::read(&licence).map_err(|e| format!("{}: {e}", licence.display()))?;
    entries.push((format!("{PACKAGE_DIR}/LICENSE"), licence_bytes.clone()));
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let zip = stage.join(zip_path(version));
    write_file(&zip, &stored_zip(&entries, dos_time(mtime_unix)))?;
    write_file(
        &stage.join("licenses/blender-addon/LICENSE"),
        &licence_bytes,
    )?;
    Ok(zip)
}

/// Files under `dir` as (name in the zip, bytes), without Python caches.
fn collect(dir: &Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if name == "__pycache__" || name.ends_with(".pyc") {
            continue;
        }
        let zip_name = format!("{prefix}/{name}");
        if path.is_dir() {
            collect(&path, &zip_name, out)?;
        } else {
            let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            out.push((zip_name, bytes));
        }
    }
    Ok(())
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// MS-DOS (time, date) of a Unix time in UTC; times before 1980 become 1980-01-01 00:00.
fn dos_time(unix: u64) -> (u16, u16) {
    /// Seconds in a day.
    const DAY: u64 = 86_400;
    /// 1980-01-01 as a Unix time.
    const DOS_EPOCH: u64 = 315_532_800;
    let unix = unix.max(DOS_EPOCH);
    let (days, secs) = (unix / DAY, unix % DAY);
    let (year, month, day) = civil_from_days(days);
    let time = ((secs / 3600) << 11) | (((secs % 3600) / 60) << 5) | ((secs % 60) / 2);
    let date = ((year - 1980) << 9) | (month << 5) | day;
    (time as u16, date as u16)
}

/// (year, month 1-12, day 1-31) of a day count since 1970-01-01 (proleptic Gregorian).
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// CRC-32 (IEEE, the one zip uses).
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// A zip of `entries` (name, bytes), stored without compression, in the given order.
fn stored_zip(entries: &[(String, Vec<u8>)], (time, date): (u16, u16)) -> Vec<u8> {
    /// "Version needed to extract": 2.0.
    const VERSION: u16 = 20;
    /// General purpose flag bit 11: names are UTF-8.
    const UTF8: u16 = 1 << 11;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let header = |sig: u32, buf: &mut Vec<u8>, central_entry: bool| {
            buf.extend_from_slice(&sig.to_le_bytes());
            if central_entry {
                buf.extend_from_slice(&(VERSION | (3 << 8)).to_le_bytes()); // made by: Unix
            }
            buf.extend_from_slice(&VERSION.to_le_bytes());
            buf.extend_from_slice(&UTF8.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes()); // stored
            buf.extend_from_slice(&time.to_le_bytes());
            buf.extend_from_slice(&date.to_le_bytes());
            buf.extend_from_slice(&crc.to_le_bytes());
            buf.extend_from_slice(&size.to_le_bytes());
            buf.extend_from_slice(&size.to_le_bytes());
            buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes()); // extra field length
        };
        header(0x0403_4B50, &mut out, false);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        header(0x0201_4B50, &mut central, true);
        central.extend_from_slice(&0u16.to_le_bytes()); // comment length
        central.extend_from_slice(&0u16.to_le_bytes()); // disk number
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
        central.extend_from_slice(&((0o100_644u32) << 16).to_le_bytes()); // rw-r--r--
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // this disk
    out.extend_from_slice(&0u16.to_le_bytes()); // disk of the central directory
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment length
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn crc32_and_dos_time_match_known_values() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
        // 2026-12-25 21:10:08 UTC.
        let (time, date) = dos_time(1_798_233_008);
        assert_eq!((time >> 11, (time >> 5) & 63, (time & 31) * 2), (21, 10, 8));
        assert_eq!(
            (1980 + (date >> 9), (date >> 5) & 15, date & 31),
            (2026, 12, 25)
        );
        assert_eq!(dos_time(0), (0, (1 << 5) | 1), "before 1980: 1980-01-01");
    }

    /// A fake add-on folder with a cache that must not go into the zip.
    fn fake_addon(root: &Path) {
        let pkg = root.join(ADDON_DIR).join(PACKAGE_DIR);
        fs::create_dir_all(pkg.join("__pycache__")).unwrap();
        fs::write(pkg.join("__init__.py"), "bl_info = {}\n").unwrap();
        fs::write(pkg.join("protocol.py"), "X = 1\n").unwrap();
        fs::write(pkg.join("__pycache__/protocol.cpython-312.pyc"), "cache").unwrap();
        fs::write(root.join(ADDON_DIR).join("LICENSE"), "GPL text\n").unwrap();
    }

    #[test]
    fn the_zip_holds_the_folder_and_the_licence_and_is_the_same_twice() {
        let dir = tempfile::tempdir().unwrap();
        fake_addon(dir.path());
        let one = dir.path().join("one");
        let two = dir.path().join("two");
        let zip = add_to_stage(dir.path(), &one, "1.0.0", 1_798_233_008).unwrap();
        add_to_stage(dir.path(), &two, "1.0.0", 1_798_233_008).unwrap();
        assert_eq!(
            zip,
            one.join("share/terrane/blender/terrane_live_link-1.0.0.zip")
        );
        let bytes = fs::read(&zip).unwrap();
        assert_eq!(bytes, fs::read(two.join(zip_path("1.0.0"))).unwrap());
        assert_eq!(
            fs::read_to_string(one.join("licenses/blender-addon/LICENSE")).unwrap(),
            "GPL text\n"
        );

        // `unzip` (when installed) reads it and lists exactly the add-on files, sorted.
        let Ok(out) = Command::new("unzip").arg("-Z1").arg(&zip).output() else {
            return;
        };
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let names: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            names,
            [
                "terrane_live_link/LICENSE",
                "terrane_live_link/__init__.py",
                "terrane_live_link/protocol.py",
            ]
        );
        let test = Command::new("unzip").arg("-tq").arg(&zip).output().unwrap();
        assert!(
            test.status.success(),
            "{}",
            String::from_utf8_lossy(&test.stdout)
        );
    }

    #[test]
    fn a_missing_addon_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let err = add_to_stage(dir.path(), &dir.path().join("s"), "1.0.0", 0).unwrap_err();
        assert!(err.contains("blender-addon"), "{err}");
    }
}
