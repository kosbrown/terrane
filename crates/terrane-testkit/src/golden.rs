//! Golden files: compare a result with a stored reference; `TERRANE_BLESS=1` writes the
//! reference instead (plan 9).
//!
//! Owner: E7.
//!
//! Layout: `<dir>/<name>.tgf` for fields (one JSON header line with kind, channels, unit and
//! region, then the values as little-endian f32), `<dir>/<name>` as given for raw bytes (for
//! example a PNG). A crate keeps its goldens in `tests/golden/` ([`Golden::for_crate`]).
//!
//! Flow: a test calls [`Golden::check_field`]. Without a file it fails with [`GoldenError::Missing`]
//! and says how to bless. With `TERRANE_BLESS=1` (or `true`/`yes`) it writes the file (atomically:
//! a temporary file, then a rename) and returns [`GoldenOutcome::Blessed`]; a later run without the
//! variable compares and returns [`GoldenOutcome::Match`] or [`GoldenError::Mismatch`].

use crate::metrics::field_diff;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::region::Region;
use thiserror::Error;

/// The environment variable that turns comparing into writing.
pub const BLESS_ENV: &str = "TERRANE_BLESS";
/// Extension of field goldens.
pub const FIELD_EXT: &str = "tgf";

/// True for `1`, `true`, `yes` and `on` (any case, surrounding space ignored).
pub fn parse_bless(v: Option<&str>) -> bool {
    matches!(
        v.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

/// True when `TERRANE_BLESS` asks to bless.
pub fn bless_requested() -> bool {
    parse_bless(std::env::var(BLESS_ENV).ok().as_deref())
}

/// The result of a successful check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoldenOutcome {
    /// The value agrees with the stored reference.
    Match,
    /// Bless mode: the reference was written.
    Blessed,
}

#[derive(Debug, Error)]
pub enum GoldenError {
    #[error("golden `{path}` is missing; run the test with {BLESS_ENV}=1 to write it")]
    Missing { path: PathBuf },
    #[error("golden `{name}` differs: {detail}")]
    Mismatch { name: String, detail: String },
    #[error("golden name `{0}` is not allowed (a-z 0-9 _ - . / only, no `..`)")]
    BadName(String),
    #[error("golden file `{path}` is unreadable: {msg}")]
    Format { path: PathBuf, msg: String },
    #[error("golden io: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Header {
    format: u32,
    kind: FieldKind,
    channels: u8,
    unit: Unit,
    region: Region,
    blake3: String,
}

/// Encode a field as golden bytes (header line + little-endian f32 values).
pub fn encode_field(f: &Field) -> Vec<u8> {
    let mut body = Vec::with_capacity(f.data().len() * 4);
    for v in f.data() {
        body.extend_from_slice(&v.to_le_bytes());
    }
    let h = Header {
        format: 1,
        kind: f.kind,
        channels: f.channels,
        unit: f.unit,
        region: f.region,
        blake3: blake3::hash(&body).to_hex().to_string(),
    };
    let mut out = serde_json::to_vec(&h).unwrap_or_default();
    out.push(b'\n');
    out.extend_from_slice(&body);
    out
}

/// Decode golden bytes made by [`encode_field`]. Errors on a bad header, a wrong length or a
/// checksum mismatch.
pub fn decode_field(bytes: &[u8]) -> Result<Field, String> {
    let nl = bytes
        .iter()
        .position(|b| *b == b'\n')
        .ok_or("no header line")?;
    let h: Header = serde_json::from_slice(&bytes[..nl]).map_err(|e| format!("header: {e}"))?;
    if h.format != 1 {
        return Err(format!("unknown format {}", h.format));
    }
    let body = &bytes[nl + 1..];
    if blake3::hash(body).to_hex().as_str() != h.blake3 {
        return Err("checksum mismatch".into());
    }
    if !body.len().is_multiple_of(4) {
        return Err("body is not a whole number of f32 values".into());
    }
    let vals: Vec<f32> = body
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let f = Field::from_vec(h.kind, h.region, h.channels, &vals).map_err(|e| e.to_string())?;
    Ok(f.with_unit(h.unit))
}

/// A golden directory with its bless setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Golden {
    dir: PathBuf,
    bless: bool,
}

fn check_name(name: &str) -> Result<(), GoldenError> {
    let ok = !name.is_empty()
        && !name.starts_with('/')
        && name
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.' | b'/')
        });
    if ok {
        Ok(())
    } else {
        Err(GoldenError::BadName(name.to_string()))
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), GoldenError> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".tmp{}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

impl Golden {
    /// Goldens in `dir`; bless mode from `TERRANE_BLESS`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Golden {
            dir: dir.into(),
            bless: bless_requested(),
        }
    }

    /// Goldens of a crate: `<manifest_dir>/tests/golden` (pass `env!("CARGO_MANIFEST_DIR")`).
    pub fn for_crate(manifest_dir: &str) -> Self {
        Golden::new(Path::new(manifest_dir).join("tests").join("golden"))
    }

    /// Override the bless mode (tests of the flow itself).
    pub fn with_bless(mut self, bless: bool) -> Self {
        self.bless = bless;
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn bless(&self) -> bool {
        self.bless
    }

    /// Path of a field golden.
    pub fn field_path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.{FIELD_EXT}"))
    }

    /// Compare a field with `<name>.tgf`: same kind, channels and region, and every value within
    /// `tol` of the golden's value range (`tol = 0`: bit-exact). Bless mode writes it.
    pub fn check_field(
        &self,
        name: &str,
        f: &Field,
        tol: f32,
    ) -> Result<GoldenOutcome, GoldenError> {
        check_name(name)?;
        let path = self.field_path(name);
        if self.bless {
            write_atomic(&path, &encode_field(f))?;
            return Ok(GoldenOutcome::Blessed);
        }
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(GoldenError::Missing { path });
            }
            Err(e) => return Err(e.into()),
        };
        let g = decode_field(&bytes).map_err(|msg| GoldenError::Format {
            path: path.clone(),
            msg,
        })?;
        let mismatch = |detail: String| GoldenError::Mismatch {
            name: name.to_string(),
            detail,
        };
        if g.unit != f.unit {
            return Err(mismatch(format!("unit {:?}, golden {:?}", f.unit, g.unit)));
        }
        let d = field_diff(&g, f).map_err(mismatch)?;
        if d.within(tol) {
            Ok(GoldenOutcome::Match)
        } else {
            Err(mismatch(format!(
                "max difference {:.3e} ({:.3e} of the range {:.3e}), rms {:.3e}, {} non-finite mismatches; tolerance {tol:e}",
                d.max_abs,
                d.rel_max(),
                d.range,
                d.rms,
                d.nonfinite_mismatch
            )))
        }
    }

    /// Compare bytes (for example an encoded PNG) with the file `<name>` exactly. Bless mode
    /// writes it.
    pub fn check_bytes(&self, name: &str, bytes: &[u8]) -> Result<GoldenOutcome, GoldenError> {
        check_name(name)?;
        let path = self.dir.join(name);
        if self.bless {
            write_atomic(&path, bytes)?;
            return Ok(GoldenOutcome::Blessed);
        }
        let g = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(GoldenError::Missing { path });
            }
            Err(e) => return Err(e.into()),
        };
        if g == bytes {
            Ok(GoldenOutcome::Match)
        } else {
            let first = g.iter().zip(bytes).position(|(a, b)| a != b);
            Err(GoldenError::Mismatch {
                name: name.to_string(),
                detail: format!(
                    "{} bytes, golden {} bytes, first difference at {:?}",
                    bytes.len(),
                    g.len(),
                    first.or(Some(g.len().min(bytes.len())))
                ),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field() -> Field {
        Field::from_fn(
            FieldKind::Height,
            Region::on_grid(2.0, -3, 7, 5, 4),
            |x, y, _| x as f32 * 10.0 + y as f32,
        )
    }

    #[test]
    fn parse_bless_values() {
        for v in ["1", "true", " YES ", "on"] {
            assert!(parse_bless(Some(v)), "{v}");
        }
        for v in ["0", "false", "", "no", "2"] {
            assert!(!parse_bless(Some(v)), "{v}");
        }
        assert!(!parse_bless(None));
        let _ = bless_requested();
    }

    #[test]
    fn encode_decode_round_trip_and_corruption() {
        let f = field().with_unit(Unit::Kilometres);
        let b = encode_field(&f);
        let g = decode_field(&b).unwrap();
        assert!(g.bits_eq(&f));
        assert_eq!(g.unit, Unit::Kilometres);
        let mut bad = b.clone();
        let n = bad.len();
        bad[n - 1] ^= 1;
        assert!(decode_field(&bad).unwrap_err().contains("checksum"));
        assert!(decode_field(b"no newline").is_err());
        assert!(decode_field(b"{}\n").is_err());
    }

    const RAMP: &str = "sub/ramp";

    /// A golden store in a fresh directory (bless off) that holds [`field`] as `sub/ramp`.
    fn blessed_golden() -> (tempfile::TempDir, Golden, Field) {
        let dir = tempfile::tempdir().unwrap();
        let g = Golden::new(dir.path()).with_bless(false);
        let f = field();
        let b = g.clone().with_bless(true);
        assert_eq!(
            b.check_field(RAMP, &f, 0.0).unwrap(),
            GoldenOutcome::Blessed
        );
        (dir, g, f)
    }

    /// `f` with one value raised by 0.01.
    fn nudged(f: &Field) -> Field {
        let mut h = f.clone();
        h.data_mut()[3] += 0.01;
        h
    }

    #[test]
    fn missing_golden_without_bless_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let g = Golden::new(dir.path()).with_bless(false);
        match g.check_field(RAMP, &field(), 0.0) {
            Err(GoldenError::Missing { path }) => assert!(path.ends_with("sub/ramp.tgf")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn bless_writes_then_matches() {
        let (_dir, g, f) = blessed_golden();
        assert!(g.clone().with_bless(true).bless());
        assert!(g.field_path(RAMP).exists());
        assert_eq!(g.check_field(RAMP, &f, 0.0).unwrap(), GoldenOutcome::Match);
    }

    #[test]
    fn small_change_needs_a_tolerance() {
        let (_dir, g, f) = blessed_golden();
        let h = nudged(&f);
        assert!(matches!(
            g.check_field(RAMP, &h, 0.0),
            Err(GoldenError::Mismatch { .. })
        ));
        assert_eq!(g.check_field(RAMP, &h, 1e-3).unwrap(), GoldenOutcome::Match);
    }

    #[test]
    fn other_region_or_unit_is_a_mismatch() {
        let (_dir, g, f) = blessed_golden();
        let mut moved = f.clone();
        moved.region = Region::on_grid(2.0, -2, 7, 5, 4);
        assert!(matches!(
            g.check_field(RAMP, &moved, 1.0),
            Err(GoldenError::Mismatch { .. })
        ));
        assert!(matches!(
            g.check_field(RAMP, &f.clone().with_unit(Unit::Ratio), 1.0),
            Err(GoldenError::Mismatch { .. })
        ));
    }

    #[test]
    fn rebless_replaces() {
        let (_dir, g, f) = blessed_golden();
        let h = nudged(&f);
        assert_eq!(
            g.clone()
                .with_bless(true)
                .check_field(RAMP, &h, 0.0)
                .unwrap(),
            GoldenOutcome::Blessed
        );
        assert_eq!(g.check_field(RAMP, &h, 0.0).unwrap(), GoldenOutcome::Match);
    }

    #[test]
    fn corrupt_file_is_a_format_error() {
        let (_dir, g, f) = blessed_golden();
        std::fs::write(g.field_path(RAMP), b"junk").unwrap();
        assert!(matches!(
            g.check_field(RAMP, &f, 0.0),
            Err(GoldenError::Format { .. })
        ));
    }

    #[test]
    fn bless_leaves_no_temporary_files() {
        let (dir, g, f) = blessed_golden();
        let b = g.clone().with_bless(true);
        assert_eq!(
            b.check_field(RAMP, &nudged(&f), 0.0).unwrap(),
            GoldenOutcome::Blessed
        );
        let left: Vec<_> = std::fs::read_dir(dir.path().join("sub"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left.len(), 1, "{left:?}");
    }

    #[test]
    fn bless_flow_for_bytes_and_names() {
        let dir = tempfile::tempdir().unwrap();
        let g = Golden::new(dir.path()).with_bless(false);
        assert!(matches!(
            g.check_bytes("a.png", b"abc"),
            Err(GoldenError::Missing { .. })
        ));
        let b = g.clone().with_bless(true);
        assert_eq!(
            b.check_bytes("a.png", b"abc").unwrap(),
            GoldenOutcome::Blessed
        );
        assert_eq!(
            g.check_bytes("a.png", b"abc").unwrap(),
            GoldenOutcome::Match
        );
        match g.check_bytes("a.png", b"abd") {
            Err(GoldenError::Mismatch { detail, .. }) => assert!(detail.contains("Some(2)")),
            other => panic!("{other:?}"),
        }
        for bad in ["", "../x", "/abs", "A.png", "a//b", "a/./b", "sp ace"] {
            assert!(
                matches!(g.check_bytes(bad, b""), Err(GoldenError::BadName(_))),
                "{bad}"
            );
        }
        let c = Golden::for_crate("/some/crate");
        assert_eq!(c.dir(), Path::new("/some/crate/tests/golden"));
    }
}
