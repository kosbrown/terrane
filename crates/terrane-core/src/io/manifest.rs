//! Export manifests (plan 5: "Every build writes `manifest.json` with hashes and `complete`").
//!
//! Owner: E5.
//!
//! The manifest lists every file of an export with its size and BLAKE3 hash, the `complete` flag
//! (false while a build runs and after a cancel, plan 2.5), and free-form sections for the build
//! (profile, threads, compute policy, adapter, per-node backend; plan 2.10). The JSON is
//! deterministic: files sorted by path, maps sorted by key, no clock unless the caller sets
//! `created`, so the same build gives the same manifest bytes for any thread count (plan 2.9).
//! It is written atomically (temporary file and rename). The tile store keeps its own manifest
//! (`tile/`, package B1).

use crate::io::common::{IoError, IoResult, read_file, write_file_atomic};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// The manifest file name.
pub const MANIFEST_NAME: &str = "manifest.json";
/// Format version written into every manifest.
pub const MANIFEST_VERSION: u32 = 1;

/// One file of an export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ManifestFile {
    /// Path relative to the export folder, with `/` separators.
    pub path: String,
    /// Format name (`png`, `tiff`, `r16`, ...).
    pub format: String,
    pub bytes: u64,
    /// BLAKE3 of the file, lower-case hex.
    pub blake3: String,
    /// Optional facts: width, height, channel, node, range, ...
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meta: BTreeMap<String, serde_json::Value>,
}

/// The manifest of an export folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportManifest {
    pub version: u32,
    pub generator: String,
    /// True only when every output was written.
    pub complete: bool,
    /// A time stamp set by the caller (left out by default so manifests compare equal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    /// Free-form sections (`build`, `world`, `gpu`, ...), sorted by key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub info: BTreeMap<String, serde_json::Value>,
    pub files: Vec<ManifestFile>,
}

impl Default for ExportManifest {
    fn default() -> Self {
        Self {
            version: MANIFEST_VERSION,
            generator: format!("terrane {}", env!("CARGO_PKG_VERSION")),
            complete: false,
            created: None,
            info: BTreeMap::new(),
            files: Vec::new(),
        }
    }
}

/// BLAKE3 and size of a file, read in 1 MiB blocks.
pub fn hash_file(path: &Path) -> IoResult<(u64, String)> {
    let mut f = std::fs::File::open(path).map_err(|e| IoError::os(path, &e))?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf).map_err(|e| IoError::os(path, &e))?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((n, h.finalize().to_hex().to_string()))
}

/// Checks a manifest path: relative, `/` separated, no `..` or empty parts.
fn check_rel(rel: &str) -> IoResult<()> {
    let p = Path::new(rel);
    let ok = !rel.is_empty()
        && !rel.contains('\\')
        && p.components().all(|c| matches!(c, Component::Normal(_)));
    if ok {
        Ok(())
    } else {
        Err(IoError::Invalid(format!(
            "manifest path {rel:?} must be relative without '..'"
        )))
    }
}

impl ExportManifest {
    /// Adds (or replaces) a file entry from bytes already in memory.
    pub fn add_bytes(
        &mut self,
        rel: &str,
        format: &str,
        bytes: &[u8],
    ) -> IoResult<&mut ManifestFile> {
        check_rel(rel)?;
        let e = ManifestFile {
            path: rel.to_string(),
            format: format.to_string(),
            bytes: bytes.len() as u64,
            blake3: blake3::hash(bytes).to_hex().to_string(),
            meta: BTreeMap::new(),
        };
        Ok(self.insert(e))
    }

    /// Adds (or replaces) a file entry by hashing `dir/rel`.
    pub fn add_file(&mut self, dir: &Path, rel: &str, format: &str) -> IoResult<&mut ManifestFile> {
        check_rel(rel)?;
        let (bytes, hash) = hash_file(&dir.join(rel))?;
        Ok(self.insert(ManifestFile {
            path: rel.to_string(),
            format: format.to_string(),
            bytes,
            blake3: hash,
            meta: BTreeMap::new(),
        }))
    }

    fn insert(&mut self, e: ManifestFile) -> &mut ManifestFile {
        let i = match self
            .files
            .binary_search_by(|f| f.path.as_str().cmp(&e.path))
        {
            Ok(i) => {
                self.files[i] = e;
                i
            }
            Err(i) => {
                self.files.insert(i, e);
                i
            }
        };
        &mut self.files[i]
    }

    /// The entry of a path.
    pub fn file(&self, rel: &str) -> Option<&ManifestFile> {
        self.files
            .binary_search_by(|f| f.path.as_str().cmp(rel))
            .ok()
            .map(|i| &self.files[i])
    }

    /// The manifest as pretty JSON bytes (deterministic).
    pub fn to_json(&self) -> IoResult<Vec<u8>> {
        let mut v = serde_json::to_vec_pretty(self).map_err(|e| IoError::Invalid(e.to_string()))?;
        v.push(b'\n');
        Ok(v)
    }

    /// Writes `dir/manifest.json` atomically.
    pub fn write(&self, dir: &Path) -> IoResult<PathBuf> {
        let p = dir.join(MANIFEST_NAME);
        write_file_atomic(&p, &self.to_json()?)?;
        Ok(p)
    }

    /// Reads `dir/manifest.json`.
    pub fn read(dir: &Path) -> IoResult<Self> {
        let b = read_file(&dir.join(MANIFEST_NAME))?;
        let m: Self = serde_json::from_slice(&b).map_err(|e| IoError::format("manifest", e))?;
        if m.version > MANIFEST_VERSION {
            return Err(IoError::unsupported(
                "manifest",
                format!("version {}", m.version),
            ));
        }
        Ok(m)
    }

    /// Re-hashes every listed file under `dir`; returns the paths that are missing or differ.
    pub fn verify(&self, dir: &Path) -> Vec<String> {
        self.files
            .iter()
            .filter(|f| {
                check_rel(&f.path).is_err()
                    || !matches!(hash_file(&dir.join(&f.path)), Ok((n, h)) if n == f.bytes && h == f.blake3)
            })
            .map(|f| f.path.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_round_trip_and_verify() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/b.png"), b"bbb").unwrap();
        std::fs::write(dir.path().join("a.r16"), b"aa").unwrap();
        let mut m = ExportManifest::default();
        m.add_file(dir.path(), "sub/b.png", "png").unwrap();
        m.add_file(dir.path(), "a.r16", "r16")
            .unwrap()
            .meta
            .insert("width".into(), 1.into());
        m.info.insert(
            "build".into(),
            serde_json::json!({"threads": 4, "compute": "cpu"}),
        );
        assert_eq!(m.files[0].path, "a.r16", "sorted by path");
        assert_eq!(m.file("sub/b.png").unwrap().bytes, 3);
        assert_eq!(
            m.file("sub/b.png").unwrap().blake3,
            blake3::hash(b"bbb").to_hex().to_string()
        );
        assert!(m.file("zzz").is_none());
        assert!(!m.complete);
        m.complete = true;
        m.write(dir.path()).unwrap();
        let back = ExportManifest::read(dir.path()).unwrap();
        assert_eq!(back, m);
        assert!(back.verify(dir.path()).is_empty());
        std::fs::write(dir.path().join("a.r16"), b"ax").unwrap();
        assert_eq!(back.verify(dir.path()), vec!["a.r16".to_string()]);
        std::fs::remove_file(dir.path().join("sub/b.png")).unwrap();
        assert_eq!(back.verify(dir.path()).len(), 2);
    }

    #[test]
    fn manifest_is_deterministic_and_replaces_entries() {
        let mut a = ExportManifest::default();
        a.add_bytes("x.png", "png", b"1").unwrap();
        a.add_bytes("w.png", "png", b"2").unwrap();
        let mut b = ExportManifest::default();
        b.add_bytes("w.png", "png", b"2").unwrap();
        b.add_bytes("x.png", "png", b"0").unwrap();
        b.add_bytes("x.png", "png", b"1").unwrap();
        assert_eq!(a.to_json().unwrap(), b.to_json().unwrap());
        assert_eq!(b.files.len(), 2);
        let text = String::from_utf8(a.to_json().unwrap()).unwrap();
        assert!(
            text.contains("\"complete\": false") && !text.contains("created"),
            "{text}"
        );
    }

    #[test]
    fn bad_paths_and_files() {
        let mut m = ExportManifest::default();
        for bad in ["", "../x", "/abs", "a/../b", "a\\b"] {
            assert!(m.add_bytes(bad, "png", b"").is_err(), "{bad}");
        }
        let dir = tempfile::tempdir().unwrap();
        assert!(m.add_file(dir.path(), "missing.png", "png").is_err());
        assert!(ExportManifest::read(dir.path()).is_err());
        std::fs::write(dir.path().join(MANIFEST_NAME), b"{").unwrap();
        assert!(matches!(
            ExportManifest::read(dir.path()),
            Err(IoError::Format { .. })
        ));
        let mut future = ExportManifest {
            version: 99,
            ..Default::default()
        };
        future.complete = true;
        future.write(dir.path()).unwrap();
        assert!(matches!(
            ExportManifest::read(dir.path()),
            Err(IoError::Unsupported { .. })
        ));
        let (n, h) = hash_file(&dir.path().join(MANIFEST_NAME)).unwrap();
        assert!(n > 0 && h.len() == 64);
    }
}
