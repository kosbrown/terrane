//! Documents written by an older Terrane still open and build the same.
//!
//! The fixture `tests/fixtures/m2/N01.terrane` was written by Terrane 0.1.0 (its generator line
//! says so). This test keeps that line on purpose: it evaluates the document as it is and a copy
//! with the generator line of this version, and the two pictures must be the same bytes. The
//! loader reads the generator line only as text, so a new version number must never change a
//! result.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The generator line of the old fixture. Do not re-save the fixture with a newer version.
const OLD_GENERATOR: &str = "\"generator\": \"terrane-core 0.1.0\"";

fn bin() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_terrane"));
    c.env_remove("TERRANE_THREADS")
        .env_remove("TERRANE_COMPUTE")
        .env_remove("TERRANE_GPU_STRICT");
    c
}

fn ok(o: &Output) {
    assert!(
        o.status.success(),
        "exit {:?}: {}",
        o.status.code(),
        String::from_utf8_lossy(&o.stderr)
    );
}

fn old_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/m2/N01.terrane")
}

/// The picture of the Output node at 128 px, computed on the CPU with 2 threads.
fn eval_output(project: &Path, out: &Path) -> Vec<u8> {
    let o = bin()
        .args(["eval", &project.display().to_string()])
        .args(["--node", "Output", "--res", "128"])
        .args(["--compute", "cpu", "--threads", "2"])
        .args(["--out", &out.display().to_string()])
        .output()
        .unwrap();
    ok(&o);
    std::fs::read(out).unwrap()
}

#[test]
fn a_document_of_version_0_1_0_opens_and_builds_the_same() {
    let old_text = std::fs::read_to_string(old_fixture()).unwrap();
    assert!(
        old_text.contains(OLD_GENERATOR),
        "the fixture must keep the generator line of 0.1.0"
    );
    let new_generator = format!(
        "\"generator\": \"terrane-core {}\"",
        env!("CARGO_PKG_VERSION")
    );
    assert_ne!(new_generator, OLD_GENERATOR, "the version is still 0.1.0");

    let dir = tempfile::tempdir().unwrap();
    let new_doc = dir.path().join("N01-new.terrane");
    std::fs::write(&new_doc, old_text.replace(OLD_GENERATOR, &new_generator)).unwrap();

    // It opens: `info` knows every node type.
    let info = bin()
        .args(["info", &old_fixture().display().to_string(), "--json"])
        .output()
        .unwrap();
    ok(&info);
    let v: serde_json::Value = serde_json::from_slice(&info.stdout).unwrap();
    assert_eq!(v["unknown_types"], 0, "{v}");

    // It builds the same picture as the same document with the new generator line.
    let old_png = eval_output(&old_fixture(), &dir.path().join("old.png"));
    let new_png = eval_output(&new_doc, &dir.path().join("new.png"));
    assert!(!old_png.is_empty());
    assert_eq!(old_png, new_png, "the generator line changed the result");
}
