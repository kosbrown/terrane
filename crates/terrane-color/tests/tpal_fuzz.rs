//! `.tpal.json` reading never panics on truncated or mutated input (M0 verification, lens "io").

use std::panic::{AssertUnwindSafe, catch_unwind};

use terrane_color::library;
use terrane_color::palette::{from_tpal_json, read_tpal, to_tpal_json, write_tpal};

#[test]
fn tpal_reader_survives_truncation_and_mutation() {
    let all = library::curated().expect("curated");
    let few = &all[..3];
    let good = to_tpal_json(few).expect("json");
    assert_eq!(from_tpal_json(&good).expect("read"), few);
    let call = |s: &str, what: &str| {
        let r = catch_unwind(AssertUnwindSafe(|| from_tpal_json(s).is_ok()));
        assert!(r.is_ok(), "reader panicked on {what}");
    };
    let b = good.as_bytes();
    for len in 0..b.len() {
        if let Ok(s) = std::str::from_utf8(&b[..len]) {
            call(s, &format!("a prefix of {len} bytes"));
            assert!(
                from_tpal_json(s).is_err(),
                "a prefix of {len} bytes was accepted"
            );
        }
    }
    // Hostile values in the places the format checks.
    for (from, to) in [
        ("\"version\": 1", "\"version\": 0"),
        ("\"version\": 1", "\"version\": 4294967295"),
        ("\"version\": 1", "\"version\": -1"),
        ("\"format\": \"", "\"format\": \"x"),
        ("\"pos\": 0.0", "\"pos\": 1e40"),
        ("\"pos\": 0.0", "\"pos\": -0.5"),
        ("\"stops\": [", "\"stops\": [], \"x\": ["),
    ] {
        assert!(good.contains(from), "the test needs `{from}` in the file");
        {
            let bad = good.replacen(from, to, 1);
            call(&bad, &format!("{from} -> {to}"));
            assert!(from_tpal_json(&bad).is_err(), "{from} -> {to} was accepted");
        }
    }
    // A duplicate id.
    let dup = to_tpal_json(&[few[0].clone(), few[0].clone()]).expect("json");
    assert!(from_tpal_json(&dup).is_err());
    // Files: round trip, a missing file, a binary file.
    let d = tempfile::tempdir().expect("tmp");
    let p = d.path().join("a.tpal.json");
    write_tpal(&p, few).expect("write");
    assert_eq!(read_tpal(&p).expect("read"), few);
    assert!(read_tpal(&d.path().join("missing.tpal.json")).is_err());
    std::fs::write(&p, [0xff, 0xfe, 0, 1]).expect("write");
    assert!(read_tpal(&p).is_err());
}
