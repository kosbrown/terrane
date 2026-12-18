//! Verification of the tile store against bad manifests, interrupted writes and reference
//! counting edge cases (M0 verification, lens "io").

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};

use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::resample::Filter;
use terrane_core::region::Region;
use terrane_core::tile::codec::Codec;
use terrane_core::tile::store::{
    LayerSpec, MANIFEST_FILE, StoreManifest, StoreOptions, TileError, TileStore,
};

fn manifest() -> StoreManifest {
    StoreManifest::new(
        Region::on_grid(2.0, 64, -32, 40, 24),
        16,
        vec![LayerSpec::new("height", FieldKind::Height, Codec::F32Lz4)],
    )
    .with_lods(2)
}

fn tile(s: &TileStore, tx: u32, ty: u32) -> (terrane_core::tile::store::TileKey, Field) {
    let k = s.key("height", 0, tx, ty).expect("key");
    let r = s.tile_region(k).expect("region");
    (
        k,
        Field::from_fn(FieldKind::Height, r, |x, y, _| x as f32 + 100.0 * y as f32),
    )
}

#[test]
fn corrupt_manifests_are_errors_not_panics() {
    let d = tempfile::tempdir().expect("tempdir");
    let s = TileStore::create(d.path(), manifest(), StoreOptions::default()).expect("create");
    let (k, f) = tile(&s, 1, 0);
    s.write_tile(k, f).expect("write");
    drop(s);
    let mp = d.path().join(MANIFEST_FILE);
    let good = fs::read_to_string(&mp).expect("manifest");
    // Every truncation.
    for len in 0..good.len() {
        fs::write(&mp, &good.as_bytes()[..len]).expect("write");
        let r = catch_unwind(AssertUnwindSafe(|| {
            TileStore::open(d.path(), StoreOptions::default())
        }));
        assert!(matches!(r, Ok(Err(_))), "truncated to {len} bytes");
    }
    // Hostile values: each must be refused by validation, or open and then read without panic.
    let v: serde_json::Value = serde_json::from_str(&good).expect("json");
    let edits: Vec<(&str, serde_json::Value)> = vec![
        ("origin_px", serde_json::json!([i64::MAX - 1, 0])),
        ("origin_px", serde_json::json!([i64::MIN, i64::MIN])),
        ("origin_px", serde_json::json!([0, (1i64 << 62)])),
        ("width", serde_json::json!(u32::MAX - 1)),
        ("height", serde_json::json!(u32::MAX - 1)),
        ("px", serde_json::json!(1e308)),
        ("px", serde_json::json!(1e-308)),
        ("tile_px", serde_json::json!(1)),
        ("lods", serde_json::json!(255)),
        ("lods", serde_json::json!(16)),
    ];
    for (key, val) in edits {
        let mut m = v.clone();
        m[key] = val.clone();
        if key == "tile_px" {
            m["width"] = serde_json::json!(1u32 << 30);
            m["height"] = serde_json::json!(1u32 << 30);
        }
        fs::write(&mp, serde_json::to_vec(&m).expect("json")).expect("write");
        let r = catch_unwind(AssertUnwindSafe(|| {
            let Ok(s) = TileStore::open(d.path(), StoreOptions::default()) else {
                return;
            };
            let m = s.manifest().clone();
            for lod in 0..m.lods.min(3) {
                let g = m.region(lod);
                let _ = m.tiles_x(lod);
                let _ = m.tile_region(lod, 0, 0);
                let small = Region::on_grid(g.px, g.world_px()[0], g.world_px()[1], 4, 4);
                let _ = m.tiles_covering(lod, &small);
                let _ = s.read_region("height", small, Filter::Bilinear);
                if let Ok(k) = s.key("height", lod, 0, 0) {
                    let _ = s.read_tile(k);
                }
            }
        }));
        assert!(r.is_ok(), "{key} = {val} made the store panic");
    }
}

#[test]
fn interrupted_write_leaves_no_torn_tile() {
    let d = tempfile::tempdir().expect("tempdir");
    let s = TileStore::create(d.path(), manifest(), StoreOptions::default()).expect("create");
    let (k, f) = tile(&s, 0, 0);
    let want = f.clone();
    s.write_tile(k, f).expect("write");
    let p = s.tile_path(k).expect("path");
    let full = fs::read(&p).expect("tile");
    drop(s);
    // A crash during a rewrite: the temporary file holds half the bytes; the tile is intact.
    let tmp = p.with_file_name(format!(
        "{}.tmp-999999-7",
        p.file_name().and_then(|n| n.to_str()).expect("name")
    ));
    fs::write(&tmp, &full[..full.len() / 2]).expect("tmp");
    // A crash during the first write of another tile: only a temporary file exists.
    let (k2, _) = {
        let s = TileStore::open(d.path(), StoreOptions::default()).expect("open");
        tile(&s, 1, 1)
    };
    let p2 = {
        let s = TileStore::open(d.path(), StoreOptions::default()).expect("open");
        s.tile_path(k2).expect("path")
    };
    fs::create_dir_all(p2.parent().expect("parent")).expect("dir");
    let tmp2 = p2.with_file_name("x0001.ttl.tmp-1-1");
    fs::write(&tmp2, b"TRNT").expect("tmp2");
    let s = TileStore::open(d.path(), StoreOptions::default()).expect("open");
    assert!(
        !tmp.exists() && !tmp2.exists(),
        "open removes temporary files"
    );
    assert_eq!(*s.read_tile(k).expect("read"), want);
    assert!(!s.has_tile(k2));
    assert!(matches!(s.read_tile(k2), Err(TileError::Missing(_))));
    assert_eq!(s.tiles_done("height", 0).expect("done"), vec![[0, 0]]);
    // A torn tile file (a crash with fsync off and a lost rename order) reads as corrupt.
    fs::write(&p, &full[..full.len() - 1]).expect("torn");
    s.clear_ram();
    assert!(matches!(s.read_tile(k), Err(TileError::Corrupt { .. })));
}

#[test]
fn reference_counts_never_underflow() {
    let d = tempfile::tempdir().expect("tempdir");
    let s = TileStore::create(d.path(), manifest(), StoreOptions::default()).expect("create");
    let (k, f) = tile(&s, 0, 0);
    s.write_tile(k, f).expect("write");
    // add_refs(k, 0) must not leave a zero count that release() then decrements.
    assert_eq!(s.add_refs(k, 0).expect("add"), 0);
    let r = catch_unwind(AssertUnwindSafe(|| s.release(k)));
    assert!(
        matches!(r, Ok(Err(TileError::NoRefs(_)))),
        "release at 0: {r:?}"
    );
    assert!(s.has_tile(k), "a release at 0 must not delete the tile");
    assert_eq!(s.refs(k), 0);
    // The normal cycle.
    assert_eq!(s.add_refs(k, 2).expect("add"), 2);
    assert_eq!(s.release(k).expect("release"), 1);
    assert!(s.has_tile(k));
    assert_eq!(s.release(k).expect("release"), 0);
    assert!(!s.has_tile(k));
    assert!(!s.tile_path(k).expect("path").exists());
    assert!(matches!(s.release(k), Err(TileError::NoRefs(_))));
    // Saturation at the top.
    let (k1, f1) = tile(&s, 1, 0);
    s.write_tile(k1, f1).expect("write");
    s.set_refs(k1, u32::MAX).expect("set");
    assert_eq!(s.add_refs(k1, 5).expect("add"), u32::MAX);
}

#[test]
fn lru_respects_the_byte_cap() {
    let d = tempfile::tempdir().expect("tempdir");
    let tile_bytes = 16 * 16 * 4;
    let opts = StoreOptions {
        ram_cap: (tile_bytes * 2 + 10) as u64,
        ..StoreOptions::default()
    };
    let s = TileStore::create(d.path(), manifest(), opts).expect("create");
    let m = s.manifest().clone();
    for ty in 0..m.tiles_y(0) {
        for tx in 0..m.tiles_x(0) {
            let (k, f) = tile(&s, tx, ty);
            s.write_tile(k, f).expect("write");
            let _ = s.read_tile(k).expect("read");
            let st = s.stats();
            assert!(st.ram_bytes <= opts.ram_cap, "{st:?}");
        }
    }
    assert!(s.stats().evictions > 0);
}
