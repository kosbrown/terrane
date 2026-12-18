//! Bench `tile` (B1): codec throughput (target for lz4: 400 MB/s, plan B1) and tile store writes
//! and reads.
//!
//! Run: `cargo bench --profile dev -p terrane-core --bench tile` (add `-- --quick` for a short run).
//! Throughput is in bytes of f32 input (the decoded tile), per call on one thread.

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::hash::hash_unit;
use terrane_core::region::Region;
use terrane_core::tile::codec::{self, Codec};
use terrane_core::tile::store::{LayerSpec, StoreManifest, StoreOptions, TileKey, TileStore};

const TILE: u32 = 2048;

/// A terrain-like height tile: broad slopes and ridges plus fine hash detail (metres, 0..2000).
fn terrain(region: Region) -> Field {
    Field::from_fn(FieldKind::Height, region, |x, y, _| {
        let (fx, fy) = (x as f32, y as f32);
        let broad = 800.0 + fx * 0.21 + fy * 0.13 + ((fx * 0.011).floor() * 37.0) % 150.0;
        let detail = hash_unit(7, 0, (x / 4) as i64, (y / 4) as i64, 0) * 12.0
            + hash_unit(7, 1, x as i64, y as i64, 0) * 0.8;
        broad + detail
    })
}

/// A mask-like tile: values 0..1 with soft edges.
fn mask(region: Region) -> Field {
    Field::from_fn(FieldKind::Mask, region, |x, y, _| {
        let d = ((x as f32 - 1024.0).abs() + (y as f32 - 1024.0).abs()) / 1024.0;
        (1.0 - d).clamp(0.0, 1.0) * (0.9 + 0.1 * hash_unit(3, 0, x as i64, y as i64, 0))
    })
}

fn bench_codecs(c: &mut Criterion) {
    let r = Region::on_grid(1.0, 0, 0, TILE, TILE);
    let h = terrain(r);
    let m = mask(r);
    let mut g = c.benchmark_group("tile_codec_2048");
    g.sample_size(10);
    g.throughput(Throughput::Bytes(h.bytes()));
    for codec in Codec::ALL {
        let f = if codec == Codec::U8Zstd { &m } else { &h };
        let fixed = (codec == Codec::U16Zstd).then_some([0.0, 4096.0]);
        let (bytes, _) = codec::encode_tile(codec, 1, TILE, TILE, f.data(), fixed).expect("encode");
        eprintln!(
            "tile_codec_2048/{}: {} bytes ({:.1} % of f32)",
            codec.name(),
            bytes.len(),
            bytes.len() as f64 / f.bytes() as f64 * 100.0
        );
        g.bench_with_input(
            BenchmarkId::new("encode", codec.name()),
            &codec,
            |b, &cd| b.iter(|| codec::encode_tile(cd, 1, TILE, TILE, black_box(f.data()), fixed)),
        );
        let mut out = vec![0.0f32; f.data().len()];
        g.bench_with_input(BenchmarkId::new("decode", codec.name()), &codec, |b, _| {
            b.iter(|| codec::decode_tile_into(black_box(&bytes), &mut out))
        });
    }
    g.finish();
}

fn bench_store(c: &mut Criterion) {
    let dir = tempfile::tempdir().expect("tempdir");
    let man = StoreManifest::new(
        Region::on_grid(1.0, 0, 0, TILE * 2, TILE),
        TILE,
        vec![LayerSpec::new("h", FieldKind::Height, Codec::F32Lz4)],
    );
    let opts = StoreOptions {
        ram_cap: 0,
        ..StoreOptions::default()
    };
    let s = TileStore::create(dir.path(), man, opts).expect("store");
    let k = TileKey::new(0, 0, 0, 0);
    let f = terrain(s.tile_region(k).expect("region"));
    let mut g = c.benchmark_group("tile_store_2048_f32lz4");
    g.sample_size(10);
    g.throughput(Throughput::Bytes(f.bytes()));
    g.bench_function("write_tile", |b| {
        b.iter(|| s.write_tile(k, f.clone()).expect("write"))
    });
    g.bench_function("read_tile_from_file", |b| {
        b.iter(|| s.read_tile(k).expect("read"))
    });
    g.finish();
}

criterion_group!(benches, bench_codecs, bench_store);
criterion_main!(benches);
